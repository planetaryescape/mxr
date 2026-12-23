import Foundation
import MxrCore
import MxrIPC

private struct DriverRequest: Decodable, Sendable {
    let op: String
    let use_discovery: Bool?
    let config_dir: String?
    let socket_path: String?
    let workspace: MxrWorkspaceIdentity?
    let timeout_ms: Double?
    let max_retries: Int?
    let name: String?
    let cancel_after_ms: Double?
    let message_id: String?
    let attachment_id: String?
    let until_event: String?
}

private struct DriverState {
    var client: MxrIPCClient?
}

private func classifyError(_ error: Error) -> String {
    if error is CancellationError {
        return "cancelled"
    }
    guard let mxrError = error as? MxrError else {
        return "unknown"
    }
    switch mxrError {
    case .cancelled:
        return "cancelled"
    case .selectionChanged:
        return "selection_changed"
    case .protocolMismatch:
        return "protocol_mismatch"
    case .workspaceConflict:
        return "workspace_conflict"
    case .unauthorized:
        return "unauthorized"
    case .timeout:
        return "timeout"
    case .unreachable, .transport, .framing:
        return "network_error"
    case .daemon(_, let code, _, _):
        if code == "workspace_conflict" {
            return "workspace_conflict"
        }
        if code == "unauthorized" {
            return "unauthorized"
        }
        return code ?? "daemon_error"
    default:
        return "unknown"
    }
}

private func workspaceJSON(_ workspace: MxrWorkspaceIdentity?) -> MxrJSONValue {
    guard let workspace else { return .null }
    return .object([
        "workspace_id": .string(workspace.workspace_id),
        "recovery_generation": .string(workspace.recovery_generation)
    ])
}

private func stdinLines() -> AsyncStream<String> {
    AsyncStream { continuation in
        DispatchQueue.global(qos: .userInitiated).async {
            while let line = readLine(strippingNewline: true) {
                continuation.yield(line)
            }
            continuation.finish()
        }
    }
}

private func writeJSONLine(_ value: MxrJSONValue, encoder: JSONEncoder) {
    guard var data = try? encoder.encode(value) else {
        let fallback = Data("{\"ok\":false,\"error\":\"encode failed\",\"error_code\":\"unknown\"}\n".utf8)
        try? FileHandle.standardOutput.write(contentsOf: fallback)
        return
    }
    data.append(0x0A)
    try? FileHandle.standardOutput.write(contentsOf: data)
}

private func handle(_ req: DriverRequest, state: inout DriverState) async throws -> MxrJSONValue {
    switch req.op {
    case "capabilities":
        return .object([
            "name": .string("mxr-sdk-swift-ipc"),
            "version": .string("0.1.0"),
            "language": .string("swift"),
            "transports": .array([.string("ipc")]),
            "features": .object([
                "selection_discovery": .bool(true),
                "own_host_selection": .bool(true),
                "token_refresh": .bool(false),
                "cancellation": .bool(true),
                "live_events": .bool(true),
                "archive_workflow": .bool(true),
                "attachments": .bool(true)
            ])
        ])

    case "connect":
        if let existing = state.client {
            await existing.close()
            state.client = nil
        }
        let timeoutSec = (req.timeout_ms ?? 10_000) / 1000.0
        let config = MxrIPCConfiguration(
            clientKind: .script,
            requestTimeout: timeoutSec,
            handshakeTimeout: min(max(timeoutSec, 2.0), 10.0),
            enforceWorkspace: req.workspace != nil,
            maxReadRetries: req.max_retries ?? 1,
            reconnectInitialBackoff: 0.025,
            reconnectMaxBackoff: 0.1
        )

        let client: MxrIPCClient
        if req.use_discovery == true {
            client = try await MxrIPCClient.connect(
                configuration: config,
                configDir: req.config_dir,
                environment: ProcessInfo.processInfo.environment
            )
        } else {
            guard let socketPath = req.socket_path, !socketPath.isEmpty else {
                throw MxrError.transport(message: "Missing socket_path for IPC connect.")
            }
            client = try await MxrIPCClient.connect(
                target: .unixSocket(path: socketPath),
                configuration: config,
                workspaceTracker: MxrWorkspaceTracker(initial: req.workspace)
            )
        }
        state.client = client
        let workspace = await client.currentObservedWorkspace() ?? req.workspace
        let protocolVersion = await client.daemonProtocolVersion
        return .object([
            "connected": .bool(true),
            "kind": .string(client.isRemote ? "remote" : "local"),
            "own_host": .bool(client.isOwnHost),
            "workspace": workspaceJSON(workspace),
            "protocol_version": protocolVersion.map { .integer(Int64($0)) } ?? .null
        ])

    case "pin_workspace":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        guard let workspace = req.workspace else {
            throw MxrError.decoding(message: "Missing workspace for pin_workspace.")
        }
        await client.pinWorkspace(workspace)
        return .object(["pinned": .bool(true)])

    case "status":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        let status = try await client.status()
        return .object([
            "ok": .bool(true),
            "protocol_version": .integer(Int64(status.protocol_version))
        ])

    case "safe_read":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        let timeoutSec = req.timeout_ms.map { $0 / 1000.0 }
        let count = try await client.count(query: "is:inbox", timeout: timeoutSec)
        return .object(["count": .integer(Int64(count))])

    case "mutation":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        guard let name = req.name else {
            throw MxrError.decoding(message: "Missing label name.")
        }
        let timeoutSec = req.timeout_ms.map { $0 / 1000.0 }
        _ = try await client.createLabel(name: name, timeout: timeoutSec)
        return .object(["created": .bool(true)])

    case "cancel_read":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        let delayMs = req.cancel_after_ms ?? 80
        let readTask = Task<UInt32, Error> {
            try await client.count(query: "is:inbox", allowRetry: false)
        }
        Task {
            try? await Task.sleep(for: .milliseconds(Int64(delayMs)))
            readTask.cancel()
        }
        _ = try await readTask.value
        return .object(["completed": .bool(true)])

    case "read_mail_roundtrip":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        let accounts = try await client.listAccounts()
        let threads = try await client.listThreads(limit: 20, offset: 0)
        guard let firstThread = threads.first else {
            throw MxrError.decoding(message: "No threads returned.")
        }
        let threadDetail = try await client.getThread(threadID: firstThread.id)
        guard let sampleMessage = threadDetail.messages.first else {
            throw MxrError.decoding(message: "Thread returned no messages.")
        }
        let body = try await client.getBody(messageID: sampleMessage.id)
        let bodyText = body.text_plain ?? body.text_html ?? ""
        let searchReply = try await client.search(query: "is:inbox", limit: 10, offset: 0)

        var attachmentMessageID: String?
        var attachmentID: String?
        let attSearch = try await client.search(query: "has:attachment", limit: 10, offset: 0)
        for hit in attSearch.results {
            let candidateBody = try await client.getBody(messageID: hit.message_id)
            if let firstAtt = candidateBody.attachments.first {
                attachmentMessageID = hit.message_id
                attachmentID = firstAtt.id
                break
            }
        }

        return .object([
            "accounts": .integer(Int64(accounts.count)),
            "threads": .integer(Int64(threads.count)),
            "body_len": .integer(Int64(bodyText.count)),
            "search_hits": .integer(Int64(searchReply.results.count)),
            "sample_message_id": .string(sampleMessage.id),
            "attachment_message_id": attachmentMessageID.map { .string($0) } ?? .null,
            "attachment_id": attachmentID.map { .string($0) } ?? .null
        ])

    case "archive_workflow":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        guard let messageID = req.message_id else {
            throw MxrError.decoding(message: "Missing message_id.")
        }
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("mxr-conf-ipc-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }
        let journal = try MxrArchiveJournal(dataDirectory: tempDir)
        let reviewed = try await client.previewArchive(messageIDs: [messageID], journal: journal)
        let submitted = try await client.submitArchive(reviewed, journal: journal)
        let settled = try await client.waitForArchive(
            identity: submitted.identity,
            pollInterval: 0.025,
            timeout: 15.0
        )
        return .object([
            "accepted": .bool(settled.accepted),
            "running": .bool(settled.running),
            "completed": .bool(settled.isCompleted),
            "operation_id": .string(settled.identity.operation_id)
        ])

    case "download_attachment":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        guard let messageID = req.message_id, let attachmentID = req.attachment_id else {
            throw MxrError.decoding(message: "Missing message_id or attachment_id.")
        }
        let downloaded = try await client.downloadAttachment(
            messageID: messageID,
            attachmentID: attachmentID
        )
        return .object([
            "filename": .string(downloaded.filename),
            "length_bytes": .integer(Int64(downloaded.lengthBytes)),
            "sha256": .string(downloaded.sha256)
        ])

    case "collect_events":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        let untilEvent = req.until_event ?? ""
        let timeoutMs = req.timeout_ms ?? 8_000
        let stream = await client.events()

        let pingTask = Task {
            try await client.ping()
        }

        let collectorTask = Task<MxrJSONValue, Never> {
            var events: [MxrJSONValue] = []
            var sawReconnect = false
            var sawLagOrReset = false
            var sawUnknown = false

            for await update in stream {
                if Task.isCancelled {
                    break
                }
                switch update {
                case .connected:
                    sawReconnect = true
                case .lagged, .resetRequired:
                    sawLagOrReset = true
                    events.append(.object(["type": .string("EventsLagged")]))
                case .event(_, let liveEvent):
                    if liveEvent.event == "EventsLagged" {
                        sawLagOrReset = true
                    }
                    if !liveEvent.isKnownEvent {
                        sawUnknown = true
                        events.append(.object([
                            "type": .string("Unknown"),
                            "raw_event": .string(liveEvent.event)
                        ]))
                    } else {
                        events.append(.object(["type": .string(liveEvent.event)]))
                    }
                    if liveEvent.event == untilEvent {
                        return .object([
                            "events": .array(events),
                            "saw_reconnect": .bool(sawReconnect),
                            "saw_lag_or_reset": .bool(sawLagOrReset),
                            "saw_unknown": .bool(sawUnknown)
                        ])
                    }
                case .workspace, .selectionChanged, .disconnected:
                    break
                }
            }
            return .object([
                "events": .array(events),
                "saw_reconnect": .bool(sawReconnect),
                "saw_lag_or_reset": .bool(sawLagOrReset),
                "saw_unknown": .bool(sawUnknown)
            ])
        }

        let timerTask = Task {
            try? await Task.sleep(for: .milliseconds(Int64(timeoutMs)))
            pingTask.cancel()
            collectorTask.cancel()
        }
        let result = await collectorTask.value
        timerTask.cancel()
        pingTask.cancel()
        return result

    case "disconnect", "teardown":
        if let client = state.client {
            await client.close()
            state.client = nil
        }
        return .object(["ok": .bool(true)])

    default:
        throw MxrError.decoding(message: "Unsupported op: \(req.op)")
    }
}

@main
struct MxrSwiftIPCDriverMain {
    static func main() async {
        let decoder = MxrJSON.makeDecoder()
        let encoder = MxrJSON.makeEncoder()
        var state = DriverState()

        for await rawLine in stdinLines() {
            let trimmed = rawLine.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.isEmpty {
                continue
            }
            let request: DriverRequest
            do {
                request = try decoder.decode(DriverRequest.self, from: Data(trimmed.utf8))
            } catch {
                writeJSONLine(
                    .object([
                        "ok": .bool(false),
                        "error": .string(error.localizedDescription),
                        "error_code": .string("invalid_json")
                    ]),
                    encoder: encoder
                )
                continue
            }

            do {
                let result = try await handle(request, state: &state)
                writeJSONLine(
                    .object([
                        "ok": .bool(true),
                        "result": result
                    ]),
                    encoder: encoder
                )
                if request.op == "teardown" {
                    break
                }
            } catch {
                writeJSONLine(
                    .object([
                        "ok": .bool(false),
                        "error": .string(error.localizedDescription),
                        "error_code": .string(classifyError(error))
                    ]),
                    encoder: encoder
                )
            }
        }
    }
}
