import Foundation
import MxrCore
import MxrHTTP
import Testing

struct MxrHTTPClientTests {
    private func makeCredentials(workspace: MxrWorkspaceIdentity? = nil) -> MxrCredentials {
        MxrCredentials(
            serverURL: "https://mxr.example",
            accessToken: "client-1:" + String(repeating: "a", count: 64),
            deviceName: "Mac",
            clientID: "client-1",
            workspaceID: workspace?.workspace_id,
            recoveryGeneration: workspace?.recovery_generation
        )
    }

    @Test func attachesProtocolBearerAndWorkspaceHeaders() async throws {
        let workspace = MxrWorkspaceIdentity(workspace_id: "ws-1", recovery_generation: "gen-1")
        let transport = ScriptedHTTPTransport { _, _ in
            MxrHTTPResponse(
                statusCode: 200,
                headers: [MxrProtocol.workspaceHeader: workspace.headerJSON!],
                data: Data("{\"accounts\":[]}".utf8)
            )
        }
        let client = MxrHTTPClient(
            credentials: makeCredentials(workspace: workspace),
            configuration: MxrHTTPConfiguration(maxReadRetries: 0),
            transport: transport
        )

        let accounts = try await client.fetchAccounts()
        #expect(accounts.isEmpty)
        let sent = try #require(transport.recordedRequests.first)
        #expect(sent.headers[MxrProtocol.protocolHeader] == String(MxrProtocol.currentVersion))
        #expect(sent.headers["Authorization"]?.hasPrefix("Bearer client-1:") == true)
        #expect(sent.headers[MxrProtocol.workspaceHeader] == workspace.headerJSON)
    }

    @Test func retriesSafeReadsOnTransient503AndTransportFailure() async throws {
        let transport = ScriptedHTTPTransport { _, attempt in
            if attempt == 1 {
                throw MxrError.unreachable(host: "mxr.example", detail: "temporary drop")
            }
            if attempt == 2 {
                return MxrHTTPResponse(
                    statusCode: 503,
                    headers: ["Retry-After": "0"],
                    data: Data("{\"error\":\"starting\"}".utf8)
                )
            }
            return MxrHTTPResponse(
                statusCode: 200,
                data: Data("{\"accounts\":[]}".utf8)
            )
        }
        let client = MxrHTTPClient(
            credentials: makeCredentials(),
            configuration: MxrHTTPConfiguration(maxReadRetries: 2, retryBaseDelay: 0.001, maxRetryDelay: 0.01),
            transport: transport
        )

        let accounts = try await client.fetchAccounts()
        #expect(accounts.isEmpty)
        #expect(transport.recordedRequests.count == 3)
    }

    @Test func neverRetriesMutationsEvenOn503OrTransportError() async {
        let transport = ScriptedHTTPTransport { _, _ in
            MxrHTTPResponse(statusCode: 503, data: Data("{\"error\":\"busy\"}".utf8))
        }
        let client = MxrHTTPClient(
            credentials: makeCredentials(),
            configuration: MxrHTTPConfiguration(maxReadRetries: 3, retryBaseDelay: 0.001, maxRetryDelay: 0.01),
            transport: transport
        )

        struct Body: Encodable { let message_ids: [String] }
        struct Reply: Decodable { let ok: Bool? }
        await #expect(throws: MxrError.self) {
            let _: Reply = try await client.post("/api/v1/mail/mutations/archive", body: Body(message_ids: ["m1"]))
        }
        #expect(transport.recordedRequests.count == 1)

        await #expect(throws: MxrError.self) {
            try await client.delete("/api/v1/mail/signatures/default")
        }
        #expect(transport.recordedRequests.count == 2)
    }

    @Test func doesNotRetryOffline503ReadResponses() async {
        let transport = ScriptedHTTPTransport { _, _ in
            MxrHTTPResponse(
                statusCode: 503,
                headers: [MxrProtocol.offlineHeader: "1"],
                data: Data("{\"error\":\"offline\"}".utf8)
            )
        }
        let client = MxrHTTPClient(
            credentials: makeCredentials(),
            configuration: MxrHTTPConfiguration(maxReadRetries: 3, retryBaseDelay: 0.001),
            transport: transport
        )
        await #expect(throws: MxrError.self) {
            _ = try await client.fetchAccounts()
        }
        #expect(transport.recordedRequests.count == 1)
    }

    @Test func detectsWorkspaceConflictsOn409AndEnforcedHeaderDrift() async throws {
        let pinned = MxrWorkspaceIdentity(workspace_id: "ws-1", recovery_generation: "1")
        let actual = MxrWorkspaceIdentity(workspace_id: "ws-2", recovery_generation: "9")

        let conflictTransport = ScriptedHTTPTransport { _, _ in
            MxrHTTPResponse(
                statusCode: 409,
                headers: [MxrProtocol.workspaceHeader: actual.headerJSON!],
                data: Data("{\"error\":\"workspace moved\",\"code\":\"workspace_conflict\"}".utf8)
            )
        }
        let conflictClient = MxrHTTPClient(
            credentials: makeCredentials(workspace: pinned),
            configuration: MxrHTTPConfiguration(maxReadRetries: 0),
            transport: conflictTransport
        )
        do {
            _ = try await conflictClient.fetchAccounts()
            Issue.record("Expected workspace conflict")
        } catch let error as MxrError {
            #expect(error.isWorkspaceConflict)
            if case .workspaceConflict(_, let expected, let observed) = error {
                #expect(expected == pinned)
                #expect(observed == actual)
            } else {
                Issue.record("Unexpected error case: \(error)")
            }
        }

        let driftTransport = ScriptedHTTPTransport { _, _ in
            MxrHTTPResponse(
                statusCode: 200,
                headers: [MxrProtocol.workspaceHeader: actual.headerJSON!],
                data: Data("{\"accounts\":[]}".utf8)
            )
        }
        let strictClient = MxrHTTPClient(
            credentials: makeCredentials(workspace: pinned),
            configuration: MxrHTTPConfiguration(maxReadRetries: 0, enforceWorkspace: true),
            transport: driftTransport
        )
        await #expect(throws: MxrError.workspaceConflict(
            message: "The server workspace changed. Refresh to continue.",
            expected: pinned,
            actual: actual
        )) {
            _ = try await strictClient.fetchAccounts()
        }
    }

    @Test func detectsProtocolMismatchAndUnauthorizedAndPermissionRequired() async {
        let oldHealth = ScriptedHTTPTransport { _, _ in
            MxrHTTPResponse(
                statusCode: 200,
                data: Data("{\"service\":\"mxr\",\"protocol_version\":30,\"min_protocol_version\":30}".utf8)
            )
        }
        let client = MxrHTTPClient(configuration: MxrHTTPConfiguration(maxReadRetries: 0), transport: oldHealth)
        await #expect(throws: MxrError.protocolMismatch(serverVersion: 30, requiredMin: MxrProtocol.minSupportedVersion)) {
            _ = try await client.checkHealth(serverURL: "https://mxr.example")
        }

        let permTransport = ScriptedHTTPTransport { _, _ in
            MxrHTTPResponse(
                statusCode: 403,
                data: Data("""
                {
                  "error": "Grant mail_send to send mail.",
                  "code": "remote_grant_required",
                  "details": {
                    "operation": "send",
                    "missing_capabilities": ["mail_send"],
                    "grant_command": "mxr serve clients grant phone --allow-send --confirm"
                  }
                }
                """.utf8)
            )
        }
        let permClient = MxrHTTPClient(
            credentials: makeCredentials(),
            configuration: MxrHTTPConfiguration(maxReadRetries: 0),
            transport: permTransport
        )
        do {
            _ = try await permClient.fetchAccounts()
            Issue.record("Expected permissionRequired")
        } catch let error as MxrError {
            if case .permissionRequired(let required) = error {
                #expect(required.capability == MxrRemoteCapability.send)
                #expect(required.operation == "send")
            } else {
                Issue.record("Unexpected error: \(error)")
            }
        } catch {
            Issue.record("Unexpected error type: \(error)")
        }
    }

    @Test func downloadAndUploadAttachmentsVerifySHA256AndChunks() async throws {
        let payload = Data("abcdefghij".utf8)
        let digest = MxrAttachmentCodec.sha256Hex(of: payload)
        let workspace = MxrWorkspaceIdentity(workspace_id: "ws-att", recovery_generation: "1")

        let transport = ScriptedHTTPTransport { request, _ in
            let path = request.url.path
            if path.hasSuffix("/transfer/metadata") {
                return MxrHTTPResponse(
                    statusCode: 200,
                    data: Data("""
                    {"message_id":"m1","attachment_id":"a1","filename":"doc.txt","mime_type":"text/plain","length_bytes":10,"max_chunk_bytes":4,"sha256":"\(digest)"}
                    """.utf8)
                )
            }
            if path.hasSuffix("/transfer/chunk") {
                let items = URLComponents(url: request.url, resolvingAgainstBaseURL: false)?.queryItems ?? []
                let offset = Int(items.first(where: { $0.name == "offset" })?.value ?? "0")!
                let length = Int(items.first(where: { $0.name == "length" })?.value ?? "0")!
                let slice = payload.subdata(in: offset..<(offset + length))
                return MxrHTTPResponse(
                    statusCode: 200,
                    data: Data("""
                    {"message_id":"m1","attachment_id":"a1","offset":\(offset),"data_base64":"\(slice.base64EncodedString())"}
                    """.utf8)
                )
            }
            if path.hasSuffix("/compose/session/attachment") {
                let obj = try JSONSerialization.jsonObject(with: request.body ?? Data()) as? [String: Any]
                let op = obj?["operation"] as? String
                if op == "begin" {
                    return MxrHTTPResponse(statusCode: 200, data: Data("{\"draft_id\":\"d1\",\"revision\":3}".utf8))
                }
                if op == "chunk" {
                    return MxrHTTPResponse(statusCode: 200, data: Data("{\"ok\":true}".utf8))
                }
                return MxrHTTPResponse(
                    statusCode: 200,
                    data: Data("{\"draft_id\":\"d1\",\"revision\":4,\"path\":\"/tmp/doc.txt\",\"filename\":\"doc.txt\",\"size_bytes\":10}".utf8)
                )
            }
            return MxrHTTPResponse(statusCode: 404)
        }

        let client = MxrHTTPClient(
            credentials: makeCredentials(workspace: workspace),
            configuration: MxrHTTPConfiguration(maxReadRetries: 0),
            transport: transport
        )

        let (downloaded, filename, mime) = try await client.downloadAttachment(messageID: "m1", attachmentID: "a1")
        #expect(downloaded == payload)
        #expect(filename == "doc.txt")
        #expect(mime == "text/plain")

        let uploaded = try await client.uploadComposeAttachment(
            draftPath: "/tmp/d1.md",
            accountID: "acct-1",
            draftID: "d1",
            filename: "doc.txt",
            mimeType: "text/plain",
            data: payload
        )
        #expect(uploaded.draft_id == "d1")
        #expect(uploaded.revision == 4)
    }

    @Test func pairingStartAndClaimStatesMapExplicitly() async throws {
        let secrets = PairingDraftSecrets.generate()
        let transport = ScriptedHTTPTransport { request, attempt in
            if attempt == 1 {
                return MxrHTTPResponse(
                    statusCode: 200,
                    data: Data("""
                    {"kind":"RemoteAuthority","response":{"result":"PairingStarted","pairing":{"request_id":"req-1","challenge":"123-456","capabilities":["mail_read"]}}}
                    """.utf8)
                )
            }
            if attempt == 2 {
                return MxrHTTPResponse(
                    statusCode: 200,
                    data: Data("""
                    {"kind":"RemoteAuthority","response":{"status":"pending"}}
                    """.utf8)
                )
            }
            return MxrHTTPResponse(
                statusCode: 200,
                data: Data("""
                {"kind":"RemoteAuthority","response":{"client":{"client_id":"mac-1","name":"Mac","capabilities":["mail_read"]}}}
                """.utf8)
            )
        }
        let client = MxrHTTPClient(configuration: MxrHTTPConfiguration(maxReadRetries: 0), transport: transport)
        let pending = try await client.startPairing(
            serverURL: "https://mxr.example",
            deviceName: "Mac",
            capabilities: [MxrRemoteCapability.read],
            secrets: secrets
        )
        #expect(pending.request_id == "req-1")

        await #expect(throws: MxrError.pairingPending) {
            _ = try await client.claimPairing(serverURL: "https://mxr.example", requestID: "req-1", secrets: secrets)
        }

        let registered = try await client.claimPairing(serverURL: "https://mxr.example", requestID: "req-1", secrets: secrets)
        #expect(registered.client_id == "mac-1")
    }

    @Test func rejectsRetryWhenRootCredentialsChangeDuringBackoff() async {
        let switched = MxrCredentials(
            serverURL: "https://other.example",
            accessToken: "client-2:" + String(repeating: "b", count: 64),
            deviceName: "Mac",
            clientID: "client-2"
        )
        var clientRef: MxrHTTPClient?
        let transport = ScriptedHTTPTransport { _, attempt in
            if attempt == 1 {
                return MxrHTTPResponse(statusCode: 503, data: Data("{\"error\":\"busy\"}".utf8))
            }
            return MxrHTTPResponse(statusCode: 200, data: Data("{\"accounts\":[]}".utf8))
        }
        let client = MxrHTTPClient(
            credentials: makeCredentials(),
            configuration: MxrHTTPConfiguration(maxReadRetries: 2, retryBaseDelay: 0.08, maxRetryDelay: 0.1),
            transport: transport
        )
        clientRef = client

        let requestTask = Task {
            try await client.fetchAccounts()
        }
        try? await Task.sleep(for: .milliseconds(20))
        await clientRef?.updateCredentials(switched)

        do {
            _ = try await requestTask.value
            Issue.record("Expected unauthorized after credential switch")
        } catch let error as MxrError {
            if case .unauthorized = error {
                #expect(true)
            } else {
                Issue.record("Unexpected error: \(error)")
            }
        } catch {
            Issue.record("Unexpected error type: \(error)")
        }
        #expect(transport.recordedRequests.count == 1)
    }
}
