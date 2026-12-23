import Foundation
import MxrCore
import MxrHTTP
import os
import Testing

private final class WorkflowHTTPTransport: MxrHTTPTransport, @unchecked Sendable {
    private let handler: @Sendable (MxrHTTPRequest) async throws -> MxrHTTPResponse
    private let countLock = OSAllocatedUnfairLock(initialState: [String: Int]())

    init(_ handler: @escaping @Sendable (MxrHTTPRequest) async throws -> MxrHTTPResponse) {
        self.handler = handler
    }

    func send(_ request: MxrHTTPRequest) async throws -> MxrHTTPResponse {
        countLock.withLock { $0["\(request.method.rawValue) \(request.url.path)", default: 0] += 1 }
        return try await handler(request)
    }

    func callCount(method: String, path: String) -> Int {
        countLock.withLock { $0["\(method) \(path)", default: 0] }
    }
}

struct MxrHTTPWorkflowTests {
    @Test func recoverableArchiveWorkflowPreviewSubmitAndWait() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("mxr-http-arch-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let journal = try MxrArchiveJournal(dataDirectory: dir)

        let workspace = MxrWorkspaceIdentity(
            workspace_id: UUID().uuidString.lowercased(),
            recovery_generation: UUID().uuidString.lowercased()
        )
        let pollCounter = OSAllocatedUnfairLock(initialState: 0)

        let transport = WorkflowHTTPTransport { request in
            switch (request.method, request.url.path) {
            case (.get, "/api/v1/mail/archive-operations/workspace"):
                let body = """
                {"kind":"ArchiveWorkspace","workspace":{"workspace_id":"\(workspace.workspace_id)","recovery_generation":"\(workspace.recovery_generation)"}}
                """
                return MxrHTTPResponse(statusCode: 200, data: Data(body.utf8))
            case (.post, "/api/v1/mail/archive-operations/preview"):
                let payload = try MxrJSON.makeDecoder().decode([String: MxrJSONValue].self, from: request.body ?? Data())
                let opID = payload["identity"]?.objectValue?["operation_id"]?.stringValue ?? UUID().uuidString.lowercased()
                let callerID = payload["identity"]?.objectValue?["caller_id"]?.stringValue ?? UUID().uuidString.lowercased()
                let body = """
                {
                  "kind":"ArchiveOperation",
                  "operation":{
                    "identity":{"operation_id":"\(opID)","caller_id":"\(callerID)","workspace":{"workspace_id":"\(workspace.workspace_id)","recovery_generation":"\(workspace.recovery_generation)"}},
                    "review_id":"rev-1",
                    "mutation_id":"mut-1",
                    "accepted":false,
                    "undo_available":false,
                    "running":false,
                    "started_at":1000,
                    "items":[{"message_id":"m-1","account_id":"a-1","provider_id":"p-1","was_inbox":true,"prior_flags_bits":0,"prior_label_provider_ids":[],"state":"pending","reason":null}]
                  }
                }
                """
                return MxrHTTPResponse(statusCode: 200, data: Data(body.utf8))
            case (.post, "/api/v1/mail/archive-operations/submit"):
                let payload = try MxrJSON.makeDecoder().decode([String: MxrJSONValue].self, from: request.body ?? Data())
                let opID = payload["identity"]?.objectValue?["operation_id"]?.stringValue ?? ""
                let callerID = payload["identity"]?.objectValue?["caller_id"]?.stringValue ?? ""
                let body = """
                {
                  "kind":"ArchiveOperation",
                  "operation":{
                    "identity":{"operation_id":"\(opID)","caller_id":"\(callerID)","workspace":{"workspace_id":"\(workspace.workspace_id)","recovery_generation":"\(workspace.recovery_generation)"}},
                    "review_id":"rev-1",
                    "mutation_id":"mut-1",
                    "accepted":true,
                    "undo_available":false,
                    "running":true,
                    "started_at":1000,
                    "items":[{"message_id":"m-1","account_id":"a-1","provider_id":"p-1","was_inbox":true,"prior_flags_bits":0,"prior_label_provider_ids":[],"state":"pending","reason":null}]
                  }
                }
                """
                return MxrHTTPResponse(statusCode: 200, data: Data(body.utf8))
            case (.post, "/api/v1/mail/archive-operations/query"):
                let payload = try MxrJSON.makeDecoder().decode([String: MxrJSONValue].self, from: request.body ?? Data())
                let opID = payload["identity"]?.objectValue?["operation_id"]?.stringValue ?? ""
                let callerID = payload["identity"]?.objectValue?["caller_id"]?.stringValue ?? ""
                let poll = pollCounter.withLock { value -> Int in
                    value += 1
                    return value
                }
                let running = poll == 1
                let state = running ? "pending" : "completed"
                let body = """
                {
                  "kind":"ArchiveOperation",
                  "operation":{
                    "identity":{"operation_id":"\(opID)","caller_id":"\(callerID)","workspace":{"workspace_id":"\(workspace.workspace_id)","recovery_generation":"\(workspace.recovery_generation)"}},
                    "review_id":"rev-1",
                    "mutation_id":"mut-1",
                    "accepted":true,
                    "undo_available":true,
                    "running":\(running ? "true" : "false"),
                    "started_at":1000,
                    "items":[{"message_id":"m-1","account_id":"a-1","provider_id":"p-1","was_inbox":true,"prior_flags_bits":0,"prior_label_provider_ids":[],"state":"\(state)","reason":null}]
                  }
                }
                """
                return MxrHTTPResponse(statusCode: 200, data: Data(body.utf8))
            default:
                return MxrHTTPResponse(statusCode: 404, data: Data())
            }
        }

        let creds = MxrCredentials(serverURL: "http://127.0.0.1:42829", accessToken: "tok", deviceName: "Test")
        let client = MxrHTTPClient(credentials: creds, transport: transport)

        let preview = try await client.previewArchive(messageIDs: ["m-1"], journal: journal)
        #expect(!preview.accepted)
        #expect(try journal.load(operationID: preview.identity.operation_id).review_id == "rev-1")

        let submitted = try await client.submitArchive(preview, journal: journal)
        #expect(submitted.accepted)
        #expect(submitted.running)

        let observedPolls = OSAllocatedUnfairLock(initialState: 0)
        let settled = try await client.waitForArchive(
            identity: submitted.identity,
            pollInterval: 0.01,
            timeout: 2.0
        ) { _ in
            observedPolls.withLock { $0 += 1 }
        }
        #expect(settled.accepted)
        #expect(!settled.running)
        #expect(settled.isCompleted)
        #expect(observedPolls.withLock { $0 } == 2)
    }

    @Test func waitForJobPollsUntilTerminalAndReturnsFailedJob() async throws {
        let pollCounter = OSAllocatedUnfairLock(initialState: 0)
        let transport = WorkflowHTTPTransport { request in
            if request.url.path == "/api/v1/mail/jobs" {
                let body = """
                {"kind":"Jobs","jobs":[{"job_id":"job-1","kind":"mutation","status":"queued","progress":{"total":2,"completed":0,"succeeded":0,"skipped":0,"failed":0},"started_at":10}]}
                """
                return MxrHTTPResponse(statusCode: 200, data: Data(body.utf8))
            }
            if request.url.path == "/api/v1/mail/jobs/job-1" {
                let poll = pollCounter.withLock { count -> Int in
                    count += 1
                    return count
                }
                let status = poll == 1 ? "running" : "failed"
                let errorField = poll == 1 ? "null" : "\"provider rejected\""
                let body = """
                {"kind":"Job","job":{"job_id":"job-1","kind":"mutation","status":"\(status)","progress":{"total":2,"completed":2,"succeeded":1,"skipped":0,"failed":1},"error":\(errorField),"started_at":10,"finished_at":20}}
                """
                return MxrHTTPResponse(statusCode: 200, data: Data(body.utf8))
            }
            return MxrHTTPResponse(statusCode: 404, data: Data())
        }

        let creds = MxrCredentials(serverURL: "http://127.0.0.1:42829", accessToken: "tok", deviceName: "Test")
        let client = MxrHTTPClient(credentials: creds, transport: transport)

        let listed = try await client.listJobs()
        #expect(listed.count == 1)
        #expect(listed[0].job_id == "job-1")

        let finalJob = try await client.waitForJob(id: "job-1", pollInterval: 0.01, timeout: 2.0)
        #expect(finalJob.status == .failed)
        #expect(finalJob.error == "provider rejected")
        #expect(pollCounter.withLock { $0 } == 2)
    }

    @Test func deduplicatesConcurrent401TokenRefreshes() async throws {
        let activeToken = OSAllocatedUnfairLock(initialState: "token-v1")
        let transport = WorkflowHTTPTransport { request in
            if request.url.path == "/api/v1/auth/local-token" {
                try await Task.sleep(for: .milliseconds(40))
                let current = activeToken.withLock { $0 }
                return MxrHTTPResponse(statusCode: 200, data: Data("{\"token\":\"\(current)\"}".utf8))
            }
            let expected = "Bearer \(activeToken.withLock { $0 })"
            if request.headers["Authorization"] != expected {
                return MxrHTTPResponse(
                    statusCode: 401,
                    data: Data("{\"error\":\"token expired\",\"code\":\"unauthorized\"}".utf8)
                )
            }
            return MxrHTTPResponse(statusCode: 200, data: Data("{\"count\":7}".utf8))
        }

        let creds = MxrCredentials(serverURL: "http://127.0.0.1:42829", accessToken: "", deviceName: "Test")
        let client = MxrHTTPClient(
            credentials: creds,
            configuration: MxrHTTPConfiguration(autoLocalToken: true),
            transport: transport
        )
        struct CountReply: Decodable, Sendable { let count: Int }

        let first: CountReply = try await client.get("/api/v1/mail/count")
        #expect(first.count == 7)
        #expect(transport.callCount(method: "GET", path: "/api/v1/auth/local-token") == 1)

        activeToken.withLock { $0 = "token-v2" }
        let results = try await withThrowingTaskGroup(of: Int.self) { group in
            for _ in 0..<6 {
                group.addTask {
                    let reply: CountReply = try await client.get("/api/v1/mail/count")
                    return reply.count
                }
            }
            var counts: [Int] = []
            for try await value in group {
                counts.append(value)
            }
            return counts
        }
        #expect(results == Array(repeating: 7, count: 6))
        #expect(transport.callCount(method: "GET", path: "/api/v1/auth/local-token") == 2)
    }

    @Test func rejectsSubmitArchiveWhenJournalEntryDiffersFromApprovedReview() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("mxr-http-mismatch-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let journal = try MxrArchiveJournal(dataDirectory: dir)

        let workspace = MxrWorkspaceIdentity(
            workspace_id: UUID().uuidString.lowercased(),
            recovery_generation: UUID().uuidString.lowercased()
        )
        let opID = UUID().uuidString.lowercased()
        let stored = MxrArchiveOperation(
            identity: MxrArchiveIdentity(
                operation_id: opID,
                caller_id: UUID().uuidString.lowercased(),
                workspace: workspace
            ),
            review_id: "rev-journal",
            mutation_id: "mut-journal",
            accepted: false,
            items: [MxrArchiveItem(message_id: "m-other", account_id: "a-1", provider_id: "p-1", was_inbox: true, state: .pending)]
        )
        try journal.retain(stored)

        let approved = MxrArchiveOperation(
            identity: MxrArchiveIdentity(
                operation_id: opID,
                caller_id: UUID().uuidString.lowercased(),
                workspace: workspace
            ),
            review_id: "rev-caller",
            mutation_id: "mut-caller",
            accepted: false,
            items: [MxrArchiveItem(message_id: "m-approved", account_id: "a-1", provider_id: "p-1", was_inbox: true, state: .pending)]
        )

        let transport = WorkflowHTTPTransport { _ in
            Issue.record("Submit must not reach the transport on journal mismatch.")
            return MxrHTTPResponse(statusCode: 500, data: Data())
        }
        let creds = MxrCredentials(serverURL: "http://127.0.0.1:42829", accessToken: "tok", deviceName: "Test")
        let client = MxrHTTPClient(credentials: creds, transport: transport)

        await #expect(throws: MxrError.self) {
            _ = try await client.submitArchive(approved, journal: journal)
        }
    }

    @Test func rejectsOversizedAttachmentMetadataBeforeAllocating() async throws {
        let transport = WorkflowHTTPTransport { _ in
            let body = """
            {"message_id":"m-1","attachment_id":"att-1","filename":"huge.bin","mime_type":"application/octet-stream","length_bytes":18446744073709551615,"max_chunk_bytes":1024,"sha256":"\(String(repeating: "a", count: 64))"}
            """
            return MxrHTTPResponse(statusCode: 200, data: Data(body.utf8))
        }
        let creds = MxrCredentials(serverURL: "http://127.0.0.1:42829", accessToken: "tok", deviceName: "Test")
        let client = MxrHTTPClient(credentials: creds, transport: transport)

        await #expect(throws: MxrError.self) {
            _ = try await client.downloadAttachmentDetails(messageID: "m-1", attachmentID: "att-1")
        }
    }
}
