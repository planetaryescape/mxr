import Foundation
import MxrCore
import MxrHTTP

private struct DriverRequest: Decodable, Sendable {
    let op: String
    let use_discovery: Bool?
    let config_dir: String?
    let bridge_url: String?
    let token: String?
    let auto_local_token: Bool?
    let workspace: MxrWorkspaceIdentity?
    let timeout_ms: Double?
    let max_retries: Int?
    let check_protocol: Bool?
    let count: Int?
    let name: String?
    let cancel_after_ms: Double?
    let message_id: String?
    let attachment_id: String?
    let until_event: String?
}

private struct CountReply: Decodable, Sendable {
    let count: Int
}

private struct SearchRow: Decodable, Sendable {
    let id: String?
    let thread_id: String?
}

private struct SearchGroup: Decodable, Sendable {
    let rows: [SearchRow]?
}

private struct SearchReply: Decodable, Sendable {
    let groups: [SearchGroup]?
}

private struct ThreadMessageSummary: Decodable, Sendable {
    let id: String
}

private struct ThreadDetailReply: Decodable, Sendable {
    let messages: [ThreadMessageSummary]?
}

private struct MessageAttachmentSummary: Decodable, Sendable {
    let id: String?
}

private struct MessageBodyPayload: Decodable, Sendable {
    let text_plain: String?
    let text_html: String?
    let attachments: [MessageAttachmentSummary]?
}

private struct MessageBodyReply: Decodable, Sendable {
    let body: MessageBodyPayload?
}

private struct CreateLabelBody: Encodable, Sendable {
    let name: String
}

private struct DriverState {
    var client: MxrHTTPClient?
    var connection: MxrHTTPConnection?
    var lastConnectRequest: DriverRequest?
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
    case .server(let status, let code, _, _):
        if status == 409 && code == "workspace_conflict" {
            return "workspace_conflict"
        }
        return code ?? "http_\(status)"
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
            "name": .string("mxr-sdk-swift-http"),
            "version": .string("0.1.0"),
            "language": .string("swift"),
            "transports": .array([.string("http")]),
            "features": .object([
                "selection_discovery": .bool(true),
                "own_host_selection": .bool(true),
                "token_refresh": .bool(true),
                "cancellation": .bool(true),
                "live_events": .bool(true),
                "archive_workflow": .bool(true),
                "attachments": .bool(true)
            ])
        ])

    case "connect":
        state.client = nil
        state.connection = nil
        state.lastConnectRequest = req
        let timeoutSec = (req.timeout_ms ?? 10_000) / 1000.0
        let maxRetries = req.max_retries ?? 2

        if req.use_discovery == true {
            let config = MxrHTTPConfiguration(
                requestTimeout: timeoutSec,
                resourceTimeout: max(timeoutSec * 2, 30),
                maxReadRetries: maxRetries,
                retryBaseDelay: 0.01,
                maxRetryDelay: 0.05,
                enforceWorkspace: true
            )
            let connection = try await MxrBridgeDiscovery.connect(
                configDir: req.config_dir,
                environment: [:],
                configuration: config
            )
            state.connection = connection
            state.client = connection.client
            if req.check_protocol == true {
                _ = try await connection.client.checkHealth(serverURL: connection.baseURL, timeout: timeoutSec)
            }
            return .object([
                "connected": .bool(true),
                "kind": .string(connection.kind.rawValue),
                "own_host": .bool(connection.ownHost),
                "workspace": workspaceJSON(connection.workspace),
                "protocol_version": .null
            ])
        }

        guard let bridgeURL = req.bridge_url, !bridgeURL.isEmpty else {
            throw MxrError.invalidURL
        }
        let token = req.token ?? ""
        let autoLocalToken = req.auto_local_token ?? token.isEmpty
        let config = MxrHTTPConfiguration(
            requestTimeout: timeoutSec,
            resourceTimeout: max(timeoutSec * 2, 30),
            maxReadRetries: maxRetries,
            retryBaseDelay: 0.01,
            maxRetryDelay: 0.05,
            enforceWorkspace: req.workspace != nil,
            autoLocalToken: autoLocalToken
        )
        let credentials = MxrCredentials(
            serverURL: bridgeURL,
            accessToken: token,
            deviceName: "MxrSwiftConformance",
            workspaceID: req.workspace?.workspace_id,
            recoveryGeneration: req.workspace?.recovery_generation
        )
        let client = MxrHTTPClient(
            credentials: credentials,
            configuration: config,
            workspaceTracker: MxrWorkspaceTracker(initial: req.workspace)
        )
        var protocolVersion: MxrJSONValue = .null
        if req.check_protocol == true {
            let health = try await client.checkHealth(serverURL: bridgeURL, timeout: timeoutSec)
            protocolVersion = .integer(Int64(health.protocol_version))
        }
        state.client = client
        return .object([
            "connected": .bool(true),
            "kind": .string("local"),
            "own_host": .bool(false),
            "workspace": workspaceJSON(req.workspace),
            "protocol_version": protocolVersion
        ])

    case "pin_workspace":
        guard let existing = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        guard let workspace = req.workspace else {
            throw MxrError.decoding(message: "Missing workspace for pin_workspace.")
        }
        guard let baseCreds = existing.currentCredentials() else {
            throw MxrError.unauthorized(message: "Missing credentials.")
        }
        let timeoutSec = (state.lastConnectRequest?.timeout_ms ?? 10_000) / 1000.0
        let config = MxrHTTPConfiguration(
            requestTimeout: timeoutSec,
            resourceTimeout: max(timeoutSec * 2, 30),
            maxReadRetries: 0,
            retryBaseDelay: 0.01,
            maxRetryDelay: 0.05,
            enforceWorkspace: true,
            autoLocalToken: existing.configuration.autoLocalToken,
            selectionStatePath: existing.configuration.selectionStatePath,
            expectedSelectionState: existing.configuration.expectedSelectionState
        )
        let updatedCreds = baseCreds.updatingWorkspace(
            id: workspace.workspace_id,
            generation: workspace.recovery_generation
        )
        state.client = MxrHTTPClient(
            credentials: updatedCreds,
            configuration: config,
            workspaceTracker: MxrWorkspaceTracker(initial: workspace)
        )
        return .object(["pinned": .bool(true)])

    case "status":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        let status = try await client.fetchAdminStatus()
        return .object([
            "ok": .bool(true),
            "protocol_version": status.protocol_version.map { .integer(Int64($0)) } ?? .null
        ])

    case "safe_read":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        let timeoutSec = req.timeout_ms.map { $0 / 1000.0 }
        let reply: CountReply = try await client.get(
            "/api/v1/mail/count",
            query: [URLQueryItem(name: "query", value: "is:inbox")],
            timeout: timeoutSec
        )
        return .object(["count": .integer(Int64(reply.count))])

    case "concurrent_reads":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        let total = req.count ?? 6
        let succeeded = try await withThrowingTaskGroup(of: Int.self) { group in
            for _ in 0..<total {
                group.addTask {
                    let reply: CountReply = try await client.get(
                        "/api/v1/mail/count",
                        query: [URLQueryItem(name: "query", value: "is:inbox")]
                    )
                    return reply.count
                }
            }
            var count = 0
            for try await _ in group {
                count += 1
            }
            return count
        }
        return .object(["succeeded": .integer(Int64(succeeded))])

    case "mutation":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        guard let name = req.name else {
            throw MxrError.decoding(message: "Missing label name.")
        }
        let timeoutSec = req.timeout_ms.map { $0 / 1000.0 }
        let _: MxrJSONValue = try await client.post(
            "/api/v1/mail/labels/create",
            body: CreateLabelBody(name: name),
            timeout: timeoutSec
        )
        return .object(["created": .bool(true)])

    case "cancel_read":
        guard let client = state.client else {
            throw MxrError.transport(message: "Driver is not connected.")
        }
        let delayMs = req.cancel_after_ms ?? 80
        let readTask = Task<CountReply, Error> {
            try await client.get(
                "/api/v1/mail/count",
                query: [URLQueryItem(name: "query", value: "is:inbox")],
                allowRetry: false
            )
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
        let accounts = try await client.fetchAccounts()
        let searchReply: SearchReply = try await client.get(
            "/api/v1/mail/search",
            query: [
                URLQueryItem(name: "q", value: "is:inbox"),
                URLQueryItem(name: "limit", value: "20")
            ]
        )
        let rows = (searchReply.groups ?? []).flatMap { $0.rows ?? [] }
        guard let firstRow = rows.first, let threadID = firstRow.thread_id else {
            throw MxrError.decoding(message: "Search returned no threads.")
        }
        let threadDetail: ThreadDetailReply = try await client.get(
            segments: ["api", "v1", "mail", "threads", threadID]
        )
        guard let sampleMessageID = threadDetail.messages?.first?.id ?? firstRow.id else {
            throw MxrError.decoding(message: "Thread returned no messages.")
        }
        let bodyReply: MessageBodyReply = try await client.get(
            segments: ["api", "v1", "mail", "messages", sampleMessageID, "body"]
        )
        let bodyText = bodyReply.body?.text_plain ?? bodyReply.body?.text_html ?? ""

        var attachmentMessageID: String?
        var attachmentID: String?
        let attSearch: SearchReply = try await client.get(
            "/api/v1/mail/search",
            query: [
                URLQueryItem(name: "q", value: "has:attachment"),
                URLQueryItem(name: "limit", value: "10")
            ]
        )
        for group in attSearch.groups ?? [] {
            for row in group.rows ?? [] {
                guard let msgID = row.id else { continue }
                let msgBody: MessageBodyReply = try await client.get(
                    segments: ["api", "v1", "mail", "messages", msgID, "body"]
                )
                if let firstAttID = msgBody.body?.attachments?.first?.id {
                    attachmentMessageID = msgID
                    attachmentID = firstAttID
                    break
                }
            }
            if attachmentID != nil {
                break
            }
        }

        return .object([
            "accounts": .integer(Int64(accounts.count)),
            "threads": .integer(Int64(rows.count)),
            "body_len": .integer(Int64(bodyText.count)),
            "search_hits": .integer(Int64(rows.count)),
            "sample_message_id": .string(sampleMessageID),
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
            .appendingPathComponent("mxr-conf-http-\(UUID().uuidString)", isDirectory: true)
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
        let downloaded = try await client.downloadAttachmentDetails(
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
        let timeoutMs = req.timeout_ms ?? 5_000
        let stream = MxrSSEStream(
            client: client,
            configuration: MxrSSEConfiguration(
                initialBackoffSeconds: 0.02,
                maxBackoffSeconds: 0.1
            )
        )
        var events: [MxrJSONValue] = []
        var connections = 0
        var sawReconnect = false
        var sawLagOrReset = false
        var sawUnknown = false

        let timeoutTask = Task {
            try? await Task.sleep(for: .milliseconds(Int64(timeoutMs)))
            await stream.stop()
        }
        defer { timeoutTask.cancel() }

        for await update in await stream.events() {
            switch update {
            case .connected:
                connections += 1
                if connections >= 2 {
                    sawReconnect = true
                }
            case .resetRequired, .lagged:
                sawLagOrReset = true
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
                    await stream.stop()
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

    case "disconnect", "teardown":
        state.client = nil
        state.connection = nil
        return .object(["ok": .bool(true)])

    default:
        throw MxrError.decoding(message: "Unsupported op: \(req.op)")
    }
}

@main
struct MxrSwiftHTTPDriverMain {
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
