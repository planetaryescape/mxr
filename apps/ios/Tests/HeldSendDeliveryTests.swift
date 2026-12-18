import Foundation
import os
import Testing
@testable import Mxr

@MainActor
struct HeldSendDeliveryTests {
    private static func makeStore(host: String, undoSeconds: Int) -> (AppStore, URL) {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let creds = MxrCredentials(
            serverURL: "https://\(host)",
            accessToken: "test-token",
            deviceName: "Test",
            workspaceID: "ws-1",
            recoveryGeneration: "1",
            isSampleMode: false
        )
        let api = MxrAPIClient(credentials: creds, protocolClasses: [StubURLProtocol.self])
        let cache = MxrCacheStore(directory: dir)
        let store = AppStore(api: api, cache: cache, loadSavedCredentials: false)
        store.credentials = creds
        store.undoSendSeconds = undoSeconds
        store.messagesData = sampleMessages(threadID: "thr-1", personEmail: "pat@example.com")
        return (store, dir)
    }

    private static func sampleMessages(threadID: String, personEmail: String) -> MxrMessagesData {
        let topic = MxrMessagesTopic(
            account_id: "acc-1",
            thread_id: threadID,
            subject: "Launch",
            state: "your_turn",
            last_at: Date(),
            message_ids: ["msg-1"],
            reply_to_message_id: "msg-1"
        )
        let row = MxrMessagesRow(
            id: "person:\(personEmail)",
            account_id: "acc-1",
            band: "your_turn",
            title: "Pat",
            person: MxrPersonRef(id: personEmail, name: "Pat", addresses: [personEmail]),
            your_turn: true,
            last_at: Date(),
            preview: MxrMessagesPreview(kind: "latest", text: "Can you ship today?", message_id: "msg-1"),
            topics: [topic]
        )
        return MxrMessagesData(your_turn: [row], row_count: 1, thread_count: 1)
    }

    private nonisolated static let waitingPeopleJSON = """
    {
      "messages": {
        "your_turn": [{
          "id": "person:pat@example.com",
          "account_id": "acc-1",
          "band": "your_turn",
          "title": "Pat",
          "person": {"id": "pat@example.com", "name": "Pat", "addresses": ["pat@example.com"]},
          "your_turn": true,
          "last_at": "2026-12-16T08:37:11Z",
          "topics": [{
            "account_id": "acc-1",
            "thread_id": "thr-1",
            "subject": "Launch",
            "state": "your_turn",
            "last_at": "2026-12-16T08:37:11Z",
            "message_count": 1,
            "message_ids": ["msg-1"],
            "reply_to_message_id": "msg-1"
          }]
        }],
        "pinned": [],
        "recent": [],
        "quiet": [],
        "row_count": 1,
        "thread_count": 1
      }
    }
    """

    private nonisolated static let clearedPeopleJSON = """
    {"messages": {"your_turn": [], "pinned": [], "recent": [], "quiet": [], "row_count": 0, "thread_count": 0}}
    """

    private nonisolated static func defaultReply(for request: URLRequest, isSent: Bool) -> StubURLProtocol.Reply {
        let path = request.url?.path ?? ""
        switch path {
        case "/api/v1/mail/scheduled-sends":
            return .init(status: 200, body: #"{"ok": true}"#)
        case "/api/v1/mail/compose/session/send":
            return .init(status: 200, body: #"{"ok": true, "state": "accepted", "draft_id": "draft-1", "message_id": "msg-sent"}"#)
        case "/api/v1/mail/people":
            return .init(status: 200, body: isSent ? clearedPeopleJSON : waitingPeopleJSON)
        case "/api/v1/mail/now":
            return .init(status: 200, body: #"{"now": {"people": {"rows": [], "total": 0, "split": {"write_with": 0, "others": 0}}, "due_soon": {"todos": [], "total": 0}}}"#)
        case "/api/v1/mail/mailbox":
            return .init(status: 200, body: #"{"mailbox": {"lens": "inbox", "view": "threads", "counts": {"total": 0, "unread": 0}, "has_more": false, "groups": []}}"#)
        case "/api/v1/mail/drafts":
            return .init(status: 200, body: #"{"drafts": []}"#)
        case "/api/v1/mail/freshness":
            return .init(status: 200, body: #"{"freshness": {"status": "fresh", "accounts": []}}"#)
        case "/api/v1/mail/threads/thr-1":
            return .init(status: 200, body: #"{"thread": {"id": "thr-1", "account_id": "acc-1", "subject": "Launch"}, "messages": [], "bodies": []}"#)
        case "/api/v1/platform/accounts":
            return .init(status: 200, body: #"{"accounts": []}"#)
        case "/api/v1/mail/arrivals":
            return .init(status: 200, body: #"{"arrivals": {"not_sure": []}}"#)
        case "/api/v1/mail/codes":
            return .init(status: 200, body: #"{"codes": []}"#)
        default:
            if path.hasPrefix("/api/v1/mail/scheduled-sends/") {
                return .init(status: 200, body: #"{"ok": true}"#)
            }
            return .init(status: 200, body: "{}")
        }
    }

    @Test func undoWindowReleasesHoldSendsImmediatelyAndRefreshesInboxAndThread() async throws {
        let host = "held-send-\(UUID().uuidString.lowercased()).example"
        let sent = OSAllocatedUnfairLock(initialState: false)
        StubURLProtocol.handle(host: host) { request, _ in
            if request.httpMethod == "POST", request.url?.path == "/api/v1/mail/compose/session/send" {
                sent.withLock { $0 = true }
            }
            return Self.defaultReply(for: request, isSent: sent.withLock { $0 })
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 10)
        defer { try? FileManager.default.removeItem(at: dir) }

        let initialRevision = store.mailRevision
        let countdown = try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: "/tmp/draft-1.md",
                draftID: "draft-1",
                accountID: "acc-1",
                expectedRevision: 3,
                threadID: "thr-1",
                replyToMessageID: "msg-1",
                reopenKind: "reply",
                label: "Pat",
                sendingMessage: "Sending to Pat",
                sentMessage: "Sent to Pat",
                undoDelayOverride: .milliseconds(25)
            ),
            store: store
        )

        #expect(store.messagesData?.your_turn.isEmpty == true)
        #expect(store.messagesData?.recent.first?.id == "person:pat@example.com")
        #expect(store.activeToast?.isUndoSendCountdown == true)

        await countdown?.value

        let seen = StubURLProtocol.seen(host: host)
        let actions = seen.map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        let holdIndex = actions.firstIndex(of: "POST /api/v1/mail/scheduled-sends")
        let releaseIndex = actions.firstIndex(of: "DELETE /api/v1/mail/scheduled-sends/draft-1")
        let sendIndex = actions.firstIndex(of: "POST /api/v1/mail/compose/session/send")

        #expect(holdIndex != nil)
        #expect(releaseIndex != nil)
        #expect(sendIndex != nil)
        if let holdIndex, let releaseIndex, let sendIndex {
            #expect(holdIndex < releaseIndex)
            #expect(releaseIndex < sendIndex)
        }
        #expect(actions.contains("GET /api/v1/mail/people"))
        #expect(actions.contains("GET /api/v1/mail/threads/thr-1"))
        #expect(store.mailRevision > initialRevision)
        #expect(store.activeToast?.message == "Sent to Pat")
    }

    @Test func undoDuringCountdownCancelsHoldRestoresInboxAndSkipsSend() async throws {
        let host = "held-undo-\(UUID().uuidString.lowercased()).example"
        StubURLProtocol.handle(host: host) { request, _ in
            Self.defaultReply(for: request, isSent: false)
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 10)
        defer { try? FileManager.default.removeItem(at: dir) }

        let countdown = try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: "/tmp/draft-1.md",
                draftID: "draft-1",
                accountID: "acc-1",
                expectedRevision: 3,
                threadID: "thr-1",
                replyToMessageID: "msg-1",
                reopenKind: "reply",
                label: "Pat",
                sendingMessage: "Sending to Pat",
                sentMessage: "Sent to Pat",
                undoReopensCompose: true,
                undoDelayOverride: .seconds(5)
            ),
            store: store
        )

        #expect(store.messagesData?.your_turn.isEmpty == true)
        await store.activeToast?.onUndo?()
        await countdown?.value

        let paths = StubURLProtocol.seen(host: host).map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        #expect(paths.contains("DELETE /api/v1/mail/scheduled-sends/draft-1"))
        #expect(!paths.contains("POST /api/v1/mail/compose/session/send"))
        #expect(store.messagesData?.your_turn.count == 1)
        #expect(store.activeCompose?.draftID == "draft-1")
    }

    @Test func externalCancel404SkipsSendAndRestoresInbox() async throws {
        let host = "held-404-\(UUID().uuidString.lowercased()).example"
        StubURLProtocol.handle(host: host) { request, _ in
            if request.httpMethod == "DELETE", request.url?.path == "/api/v1/mail/scheduled-sends/draft-1" {
                return .init(status: 404, body: #"{"error": "Send not scheduled"}"#)
            }
            return Self.defaultReply(for: request, isSent: false)
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 10)
        defer { try? FileManager.default.removeItem(at: dir) }

        let countdown = try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: "/tmp/draft-1.md",
                draftID: "draft-1",
                accountID: "acc-1",
                expectedRevision: 3,
                threadID: "thr-1",
                replyToMessageID: "msg-1",
                reopenKind: "reply",
                label: "Pat",
                sendingMessage: "Sending to Pat",
                sentMessage: "Sent to Pat",
                undoDelayOverride: .milliseconds(25)
            ),
            store: store
        )
        await countdown?.value

        let paths = StubURLProtocol.seen(host: host).map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        #expect(!paths.contains("POST /api/v1/mail/compose/session/send"))
        #expect(store.messagesData?.your_turn.count == 1)
        #expect(store.activeToast?.message == "Not sent. The draft is in Drafts.")
    }

    @Test func daemonAlreadyStarted422RefreshesWithoutResending() async throws {
        let host = "held-422-\(UUID().uuidString.lowercased()).example"
        StubURLProtocol.handle(host: host) { request, _ in
            if request.httpMethod == "DELETE", request.url?.path == "/api/v1/mail/scheduled-sends/draft-1" {
                return .init(status: 422, body: #"{"error": "Scheduled send already started"}"#)
            }
            return Self.defaultReply(for: request, isSent: true)
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 10)
        defer { try? FileManager.default.removeItem(at: dir) }

        let initialRevision = store.mailRevision
        let countdown = try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: "/tmp/draft-1.md",
                draftID: "draft-1",
                accountID: "acc-1",
                expectedRevision: 3,
                threadID: "thr-1",
                replyToMessageID: "msg-1",
                reopenKind: "reply",
                label: "Pat",
                sendingMessage: "Sending to Pat",
                sentMessage: "Sent to Pat",
                undoDelayOverride: .milliseconds(25)
            ),
            store: store
        )
        await countdown?.value

        let paths = StubURLProtocol.seen(host: host).map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        #expect(!paths.contains("POST /api/v1/mail/compose/session/send"))
        #expect(paths.contains("GET /api/v1/mail/people"))
        #expect(store.mailRevision > initialRevision)
        #expect(store.activeToast?.message == "Sent to Pat")
    }

    @Test func immediateSendWhenUndoDisabledSendsAndRefreshesInbox() async throws {
        let host = "held-immediate-\(UUID().uuidString.lowercased()).example"
        StubURLProtocol.handle(host: host) { request, _ in
            Self.defaultReply(for: request, isSent: true)
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }

        let initialRevision = store.mailRevision
        let task = try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: "/tmp/draft-1.md",
                draftID: "draft-1",
                accountID: "acc-1",
                expectedRevision: 3,
                threadID: "thr-1",
                replyToMessageID: "msg-1",
                reopenKind: "reply",
                label: "Pat",
                sendingMessage: "Sending to Pat",
                sentMessage: "Sent to Pat"
            ),
            store: store
        )
        #expect(task == nil)

        let paths = StubURLProtocol.seen(host: host).map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        #expect(!paths.contains("POST /api/v1/mail/scheduled-sends"))
        #expect(paths.contains("POST /api/v1/mail/compose/session/send"))
        #expect(paths.contains("GET /api/v1/mail/people"))
        #expect(paths.contains("GET /api/v1/mail/threads/thr-1"))
        #expect(store.mailRevision > initialRevision)
        #expect(store.messagesData?.your_turn.isEmpty == true)
    }

    @Test func sseOperationCompletedForSendRecoveryRefreshesInboxAndBumpsRevision() async throws {
        let host = "held-sse-\(UUID().uuidString.lowercased()).example"
        StubURLProtocol.handle(host: host) { request, _ in
            Self.defaultReply(for: request, isSent: true)
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 10)
        defer { try? FileManager.default.removeItem(at: dir) }

        let initialRevision = store.mailRevision
        let raw = Data(#"{"event":"OperationCompleted","operation":"send_recovery","account_id":"acc-1"}"#.utf8)
        let ev = try MxrJSON.makeDecoder().decode(MxrDaemonEvent.self, from: raw)
        #expect(ev.operation == "send_recovery")

        await store.handleSSEUpdate(.event(cursor: "1", event: ev))

        let paths = StubURLProtocol.seen(host: host).map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        #expect(paths.contains("GET /api/v1/mail/people"))
        #expect(store.mailRevision > initialRevision)
    }
}
