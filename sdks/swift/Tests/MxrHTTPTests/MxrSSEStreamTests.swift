import Foundation
import MxrCore
import MxrHTTP
import Testing

struct MxrSSEStreamTests {
    @Test func parserHandlesCommentsMultiLineDataResetAndCRLF() {
        var parser = MxrSSEParser()
        #expect(parser.feedLine(": ping") == nil)
        #expect(parser.feedLine("id: 42\r") == nil)
        #expect(parser.feedLine("event: message\r") == nil)
        #expect(parser.feedLine("data: {\"event\":\"MailChanged\"}") == nil)
        let frame = parser.feedLine("")
        #expect(frame == MxrSSEFrame(event: "message", id: "42", data: "{\"event\":\"MailChanged\"}"))

        #expect(parser.feedLine("event: reset") == nil)
        #expect(parser.feedLine("id: 99") == nil)
        #expect(parser.feedLine("data: {\"reason\":\"cannot_calculate_changes\"}") == nil)
        let reset = parser.feedLine("")
        #expect(reset?.event == "reset")
        #expect(reset?.id == "99")
    }

    @Test func streamHandlesReconnectCursorResetLagAndUnknownEvents() async throws {
        let creds = MxrCredentials(
            serverURL: "https://mxr.example",
            accessToken: "client-1:" + String(repeating: "a", count: 64),
            deviceName: "Mac",
            clientID: "client-1"
        )
        let httpClient = MxrHTTPClient(credentials: creds)

        let sseTransport = ScriptedSSETransport { _, attempt in
            if attempt == 1 {
                let lines = AsyncThrowingStream<String, Error> { continuation in
                    continuation.yield(": ping")
                    continuation.yield("id: cur-1")
                    continuation.yield("data: {\"event\":\"MailChanged\"}")
                    continuation.yield("")
                    continuation.yield("id: cur-2")
                    continuation.yield("data: {\"event\":\"FutureUnseenEvent\",\"extra\":1}")
                    continuation.yield("")
                    continuation.finish()
                }
                return (200, [:], lines)
            }
            if attempt == 2 {
                let lines = AsyncThrowingStream<String, Error> { continuation in
                    continuation.yield("id: cur-3")
                    continuation.yield("data: {\"event\":\"EventsLagged\",\"skipped\":7}")
                    continuation.yield("")
                    continuation.yield("event: reset")
                    continuation.yield("id: cur-4")
                    continuation.yield("data: {\"reason\":\"cannot_calculate_changes\",\"cursor\":\"cur-4\"}")
                    continuation.yield("")
                    continuation.finish()
                }
                return (200, [:], lines)
            }
            return (401, [:], AsyncThrowingStream { $0.finish() })
        }

        let stream = MxrSSEStream(
            client: httpClient,
            configuration: MxrSSEConfiguration(initialBackoffSeconds: 0.01, maxBackoffSeconds: 0.02),
            transport: sseTransport
        )

        var received: [MxrStreamEvent] = []
        for await item in await stream.events() {
            received.append(item)
            if case .disconnected(let err) = item, case .unauthorized = err {
                break
            }
        }
        await stream.stop()

        let requests = sseTransport.recordedRequests
        #expect(requests.count == 3)
        #expect(requests[0].value(forHTTPHeaderField: "Last-Event-ID") == nil)
        #expect(requests[1].value(forHTTPHeaderField: "Last-Event-ID") == "cur-2")
        #expect(requests[1].url?.query?.contains("since=cur-2") == true)
        #expect(requests[2].value(forHTTPHeaderField: "Last-Event-ID") == "cur-4")

        #expect(received.contains(where: {
            if case .event(let cursor, let event) = $0 {
                return cursor == "cur-2" && event.event == "FutureUnseenEvent" && !event.isKnownEvent
            }
            return false
        }))
        #expect(received.contains(.lagged(skipped: 7)))
        #expect(received.contains(.resetRequired(cursor: "cur-4", reason: "cannot_calculate_changes")))
    }

    @Test func workspaceChangeClearsCursorBeforeReconnect() async {
        let ws1 = MxrWorkspaceIdentity(workspace_id: "ws-1", recovery_generation: "1")
        let ws2 = MxrWorkspaceIdentity(workspace_id: "ws-2", recovery_generation: "2")
        let creds = MxrCredentials(
            serverURL: "https://mxr.example",
            accessToken: "client-1:" + String(repeating: "a", count: 64),
            deviceName: "Mac",
            clientID: "client-1",
            workspaceID: ws1.workspace_id,
            recoveryGeneration: ws1.recovery_generation
        )
        let httpClient = MxrHTTPClient(credentials: creds)

        let sseTransport = ScriptedSSETransport { _, attempt in
            if attempt == 1 {
                let lines = AsyncThrowingStream<String, Error> { continuation in
                    continuation.yield("id: old-cursor")
                    continuation.yield("data: {\"event\":\"MailChanged\"}")
                    continuation.yield("")
                    continuation.finish()
                }
                return (200, [:], lines)
            }
            return (401, [:], AsyncThrowingStream { $0.finish() })
        }

        let stream = MxrSSEStream(
            client: httpClient,
            configuration: MxrSSEConfiguration(initialBackoffSeconds: 0.02, maxBackoffSeconds: 0.05),
            transport: sseTransport
        )

        var sawFirstEvent = false
        for await item in await stream.events() {
            if !sawFirstEvent, case .event(let cursor, _) = item, cursor == "old-cursor" {
                sawFirstEvent = true
                httpClient.workspaceTracker.observe(ws2)
            }
            if case .disconnected(let err) = item, case .unauthorized = err {
                break
            }
        }
        await stream.stop()

        let requests = sseTransport.recordedRequests
        #expect(requests.count == 2)
        #expect(requests[1].value(forHTTPHeaderField: "Last-Event-ID") == nil)
    }

    @Test func discardsTruncatedFrameAtEOFAndFinishesStreamOnTerminalAuthError() async {
        let creds = MxrCredentials(
            serverURL: "https://mxr.example",
            accessToken: "client-1:" + String(repeating: "a", count: 64),
            deviceName: "Mac",
            clientID: "client-1"
        )
        let httpClient = MxrHTTPClient(credentials: creds)
        let sseTransport = ScriptedSSETransport { _, attempt in
            if attempt == 1 {
                let lines = AsyncThrowingStream<String, Error> { continuation in
                    continuation.yield("id: good-1")
                    continuation.yield("data: {\"event\":\"MailChanged\"}")
                    continuation.yield("")
                    continuation.yield("id: truncated-2")
                    continuation.yield("data: {\"event\":\"MailChanged\"")
                    continuation.finish()
                }
                return (200, [:], lines)
            }
            return (401, [:], AsyncThrowingStream { $0.finish() })
        }

        let stream = MxrSSEStream(
            client: httpClient,
            configuration: MxrSSEConfiguration(initialBackoffSeconds: 0.01, maxBackoffSeconds: 0.02),
            transport: sseTransport
        )

        var received: [MxrStreamEvent] = []
        for await item in await stream.events() {
            received.append(item)
        }

        let requests = sseTransport.recordedRequests
        #expect(requests.count == 2)
        #expect(requests[1].value(forHTTPHeaderField: "Last-Event-ID") == "good-1")
        #expect(received.contains(where: {
            if case .disconnected(let err) = $0, case .unauthorized = err { return true }
            return false
        }))
    }
}
