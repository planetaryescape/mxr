import Foundation
import MxrCore
import MxrIPC
import os
import Testing

private actor WorkflowMockIPCTransport: MxrIPCFrameTransport {
    nonisolated let description: String = "workflow-mock-ipc"
    nonisolated let pipelinesDeclaration: Bool = false
    nonisolated let authToken: String? = nil
    private var outgoingQueue: [Data] = []
    private var waiters: [CheckedContinuation<Data, Error>] = []
    private var closed = false
    private let handler: @Sendable (MxrIPCMessage) -> [MxrIPCMessage]

    init(handler: @escaping @Sendable (MxrIPCMessage) -> [MxrIPCMessage]) {
        self.handler = handler
    }

    func sendFrame(_ data: Data) async throws {
        guard !closed else {
            throw MxrError.transport(message: "Closed")
        }
        let message = try MxrJSON.makeDecoder().decode(MxrIPCMessage.self, from: data)
        let responses = handler(message)
        for reply in responses {
            let encoded = try MxrJSON.makeEncoder().encode(reply)
            if !waiters.isEmpty {
                waiters.removeFirst().resume(returning: encoded)
            } else {
                outgoingQueue.append(encoded)
            }
        }
    }

    func receiveFrame() async throws -> Data {
        if !outgoingQueue.isEmpty {
            return outgoingQueue.removeFirst()
        }
        if closed {
            throw MxrError.transport(message: "EOF")
        }
        return try await withCheckedThrowingContinuation { continuation in
            waiters.append(continuation)
        }
    }

    func close() async {
        closed = true
        let pending = waiters
        waiters.removeAll()
        for waiter in pending {
            waiter.resume(throwing: MxrError.transport(message: "Closed"))
        }
    }
}

struct MxrIPCWorkflowTests {
    @Test func archiveWorkflowAndJobWaitingOverIPC() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("mxr-ipc-arch-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let journal = try MxrArchiveJournal(dataDirectory: dir)

        let workspace = MxrWorkspaceIdentity(
            workspace_id: UUID().uuidString.lowercased(),
            recovery_generation: UUID().uuidString.lowercased()
        )
        let archivePolls = OSAllocatedUnfairLock(initialState: 0)
        let jobPolls = OSAllocatedUnfairLock(initialState: 0)

        let transport = WorkflowMockIPCTransport { message in
            guard case .request(let request) = message.payload else { return [] }
            switch request {
            case .declareClient:
                return [MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.ack)))]
            case .getDaemonIdentity:
                return [MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.ok(.daemonIdentity(MxrIPCDaemonIdentity(
                        protocol_version: MxrProtocol.currentVersion,
                        daemon_version: "0.6.0",
                        daemon_build_id: "test",
                        daemon_pid: 1
                    ))))
                )]
            case .getArchiveWorkspace:
                return [MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.archiveWorkspace(workspace))))]
            case .raw(let cmd, let fields, _):
                if cmd == "PreviewArchive" {
                    let opID = fields["identity"]?.objectValue?["operation_id"]?.stringValue ?? UUID().uuidString.lowercased()
                    let callerID = fields["identity"]?.objectValue?["caller_id"]?.stringValue ?? UUID().uuidString.lowercased()
                    let op = MxrArchiveOperation(
                        identity: MxrArchiveIdentity(operation_id: opID, caller_id: callerID, workspace: workspace),
                        review_id: "rev-ipc",
                        mutation_id: "mut-ipc",
                        accepted: false,
                        running: false,
                        started_at: 100,
                        items: [MxrArchiveItem(message_id: "m-ipc", account_id: "acc-1", provider_id: "p-1", was_inbox: true, state: .pending)]
                    )
                    return [MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.archiveOperation(op))))]
                }
                if cmd == "SubmitArchive" {
                    let opID = fields["identity"]?.objectValue?["operation_id"]?.stringValue ?? ""
                    let callerID = fields["identity"]?.objectValue?["caller_id"]?.stringValue ?? ""
                    let op = MxrArchiveOperation(
                        identity: MxrArchiveIdentity(operation_id: opID, caller_id: callerID, workspace: workspace),
                        review_id: "rev-ipc",
                        mutation_id: "mut-ipc",
                        accepted: true,
                        running: true,
                        started_at: 100,
                        items: [MxrArchiveItem(message_id: "m-ipc", account_id: "acc-1", provider_id: "p-1", was_inbox: true, state: .pending)]
                    )
                    return [MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.archiveOperation(op))))]
                }
                if cmd == "GetArchiveOperation" {
                    let opID = fields["identity"]?.objectValue?["operation_id"]?.stringValue ?? ""
                    let callerID = fields["identity"]?.objectValue?["caller_id"]?.stringValue ?? ""
                    let poll = archivePolls.withLock { value -> Int in
                        value += 1
                        return value
                    }
                    let op = MxrArchiveOperation(
                        identity: MxrArchiveIdentity(operation_id: opID, caller_id: callerID, workspace: workspace),
                        review_id: "rev-ipc",
                        mutation_id: "mut-ipc",
                        accepted: true,
                        undo_available: true,
                        running: poll == 1,
                        started_at: 100,
                        items: [MxrArchiveItem(message_id: "m-ipc", account_id: "acc-1", provider_id: "p-1", was_inbox: true, state: poll == 1 ? .pending : .completed)]
                    )
                    return [MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.archiveOperation(op))))]
                }
                return []
            case .listJobs:
                let job = MxrJob(
                    job_id: "job-ipc",
                    kind: "mutation",
                    status: .running,
                    progress: MxrJobProgress(total: 1, completed: 0, succeeded: 0, skipped: 0, failed: 0)
                )
                return [MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.jobs([job]))))]
            case .getJob(let jobID):
                let poll = jobPolls.withLock { value -> Int in
                    value += 1
                    return value
                }
                let job = MxrJob(
                    job_id: jobID,
                    kind: "mutation",
                    status: poll == 1 ? .running : .succeeded,
                    progress: MxrJobProgress(total: 1, completed: poll == 1 ? 0 : 1, succeeded: poll == 1 ? 0 : 1, skipped: 0, failed: 0)
                )
                return [MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.job(job))))]
            default:
                return []
            }
        }

        let client = try await MxrIPCClient.connect(transport: transport)
        let preview = try await client.previewArchive(messageIDs: ["m-ipc"], journal: journal)
        #expect(!preview.accepted)

        let submitted = try await client.submitArchive(preview, journal: journal)
        #expect(submitted.accepted)

        let settled = try await client.waitForArchive(identity: submitted.identity, pollInterval: 0.01, timeout: 2.0)
        #expect(settled.isCompleted)
        #expect(!settled.running)

        let jobs = try await client.listJobs()
        #expect(jobs.count == 1)

        let completedJob = try await client.waitForJob(id: "job-ipc", pollInterval: 0.01, timeout: 2.0)
        #expect(completedJob.status == .succeeded)
        #expect(completedJob.progress.succeeded == 1)

        await client.close()
    }

    @Test func rejectsOverflowingAttachmentChunkOffsetWithoutTrapping() throws {
        let request = MxrIPCRequest.readAttachmentChunk(
            messageID: "m-1",
            attachmentID: "att-1",
            offset: UInt64.max,
            length: 1024
        )
        #expect(throws: MxrError.self) {
            _ = try MxrJSON.makeEncoder().encode(request)
        }
    }
}
