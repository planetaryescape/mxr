import Foundation
import Testing
@testable import Mxr

struct RuleApplyTests {
    private func client(host: String) -> MxrAPIClient {
        MxrAPIClient(
            credentials: MxrCredentials(serverURL: "https://\(host)", accessToken: "phone-1:secret", deviceName: "Test phone", clientID: "phone-1"),
            protocolClasses: [StubURLProtocol.self]
        )
    }

    private static func mutation(_ id: String?, succeeded: Int = 2) -> StubURLProtocol.Reply {
        let mutationID = id.map { "\"\($0)\"" } ?? "null"
        return .init(status: 200, body: """
        {"ok": true, "result": {"requested": 2, "succeeded": \(succeeded), "mutation_id": \(mutationID), "undo_unavailable": \(id == nil)}}
        """)
    }

    private static let ok = StubURLProtocol.Reply(status: 200, body: #"{"ok": true}"#)
    private static let broken = StubURLProtocol.Reply(status: 500, body: #"{"error": "provider offline"}"#)

    private static func undoneIDs(host: String) -> [String] {
        zip(StubURLProtocol.seen(host: host), StubURLProtocol.sentBodies(host: host)).compactMap { request, body in
            guard request.url?.path == "/api/v1/mail/mutations/undo",
                  let json = try? JSONSerialization.jsonObject(with: body) as? [String: Any] else { return nil }
            return json["mutation_id"] as? String
        }
    }

    private static func paths(host: String) -> [String] {
        StubURLProtocol.seen(host: host).compactMap { $0.url?.path }
    }

    private let actions: [MxrRuleMailAction] = [.labelAdd("Receipts"), .star, .archive]

    @Test func keepsEveryMutationAndUndoesThemInReverse() async throws {
        let host = "rules-apply-all.mxr.test"
        StubURLProtocol.handle(host: host) { request, _ in
            switch request.url?.path {
            case "/api/v1/mail/mutations/labels": Self.mutation("m-label")
            case "/api/v1/mail/mutations/star": Self.mutation("m-star", succeeded: 1)
            case "/api/v1/mail/mutations/archive": Self.mutation("m-archive")
            default: Self.ok
            }
        }
        let api = client(host: host)
        let result = try await api.runRuleMailActions(actions, messageIDs: ["a", "b"])
        #expect(result.mutationIDs == ["m-label", "m-star", "m-archive"])
        #expect(result.canUndo)
        #expect(result.succeeded == 1)

        try await api.undoMutations(result.mutationIDs)
        #expect(Self.undoneIDs(host: host) == ["m-archive", "m-star", "m-label"])
    }

    @Test func aStepWithoutUndoMeansNoUndoButton() async throws {
        let host = "rules-apply-no-undo.mxr.test"
        StubURLProtocol.handle(host: host) { request, _ in
            request.url?.path == "/api/v1/mail/mutations/star" ? Self.mutation(nil) : Self.mutation("m-\(request.url?.lastPathComponent ?? "")")
        }
        let result = try await client(host: host).runRuleMailActions(actions, messageIDs: ["a", "b"])
        #expect(result.mutationIDs == ["m-labels", "m-archive"])
        #expect(!result.canUndo)
    }

    @Test func aMidwayFailureRollsBackTheStepsThatRan() async {
        let host = "rules-apply-rollback.mxr.test"
        StubURLProtocol.handle(host: host) { request, _ in
            switch request.url?.path {
            case "/api/v1/mail/mutations/labels": Self.mutation("m-label")
            case "/api/v1/mail/mutations/star": Self.mutation("m-star")
            case "/api/v1/mail/mutations/archive": Self.broken
            default: Self.ok
            }
        }
        do {
            _ = try await client(host: host).runRuleMailActions(actions, messageIDs: ["a", "b"])
            Issue.record("Apply should fail")
        } catch let error as MxrRuleApplyError {
            #expect(error.failedAction == "Archive")
            #expect(error.ranBefore == ["Label Receipts", "Star"])
            #expect(error.notUndone.isEmpty)
            #expect(error.errorDescription == "Could not archive. provider offline. The earlier steps were undone, so nothing changed.")
        } catch {
            Issue.record("Unexpected error \(error)")
        }
        #expect(Self.undoneIDs(host: host) == ["m-star", "m-label"])
    }

    @Test func aFailedRollbackNamesWhatStillChanged() async {
        let host = "rules-apply-stuck.mxr.test"
        StubURLProtocol.handle(host: host) { request, body in
            switch request.url?.path {
            case "/api/v1/mail/mutations/labels": return Self.mutation("m-label")
            case "/api/v1/mail/mutations/star": return Self.mutation(nil)
            case "/api/v1/mail/mutations/archive": return Self.broken
            case "/api/v1/mail/mutations/undo":
                return String(decoding: body, as: UTF8.self).contains("m-label") ? Self.broken : Self.ok
            default: return Self.ok
            }
        }
        do {
            _ = try await client(host: host).runRuleMailActions(actions, messageIDs: ["a", "b"])
            Issue.record("Apply should fail")
        } catch let error as MxrRuleApplyError {
            #expect(error.notUndone == ["Label Receipts", "Star"])
            #expect(error.errorDescription?.contains("could not be undone: Label Receipts, Star") == true)
        } catch {
            Issue.record("Unexpected error \(error)")
        }
    }

    @Test func aFirstStepFailureKeepsTheServerError() async {
        let host = "rules-apply-first.mxr.test"
        StubURLProtocol.handle(host: host) { _, _ in Self.broken }
        await #expect(throws: MxrAPIError.serverError(status: 500, code: nil, message: "provider offline")) {
            _ = try await client(host: host).runRuleMailActions(actions, messageIDs: ["a"])
        }
        #expect(Self.paths(host: host) == ["/api/v1/mail/mutations/labels"])
    }

    @Test func undoReportsHowManyChangesItReverted() async {
        let host = "rules-undo-partial.mxr.test"
        StubURLProtocol.handle(host: host) { _, body in
            String(decoding: body, as: UTF8.self).contains("m-2") ? Self.broken : Self.ok
        }
        await #expect(throws: MxrUndoIncompleteError(undone: 2, total: 3, reason: "provider offline")) {
            try await client(host: host).undoMutations(["m-1", "m-2", "m-3"])
        }
        #expect(Self.undoneIDs(host: host) == ["m-3", "m-2", "m-1"])
    }

    @Test func searchPreviewSaysWhenThereIsMore() {
        func page(_ count: Int, hasMore: Bool, total: Int) -> MxrSearchPage {
            let rows = (0..<count).map {
                MxrMessageRow(id: "m\($0)", kind: "message", account_id: "a", thread_id: "t\($0)", sender: "S", subject: "Hi", snippet: "", date: Date())
            }
            return MxrSearchPage(
                scope: "messages", sort: "date", mode: "lexical", total: UInt32(total), has_more: hasMore,
                next_offset: nil, groups: [MxrMessageGroup(id: "g", label: "All", rows: rows)]
            )
        }

        let full = MxrRulePreview(search: page(12, hasMore: false, total: 12), limit: 50)
        #expect(full.complete)
        #expect(full.notice == nil)
        #expect(full.messageIDs.count == 12)

        let over = MxrRulePreview(search: page(51, hasMore: true, total: 180), limit: 50)
        #expect(!over.complete)
        #expect(over.messageIDs.count == 50)
        #expect(over.notice == "Showing the first 50 of 180. Apply acts on these 50. Run it again for the rest.")

        let unknownTotal = MxrRulePreview(search: page(51, hasMore: false, total: 51), limit: 50)
        #expect(!unknownTotal.complete)
        #expect(unknownTotal.messageIDs.count == 50)
        #expect(unknownTotal.notice == "Showing the first 50 of 51. Apply acts on these 50. Run it again for the rest.")

        let flagged = MxrRulePreview(search: page(50, hasMore: true, total: 50), limit: 50)
        #expect(!flagged.complete)
        #expect(flagged.notice == "Showing the first 50. More mail matches. Apply acts on these 50. Run it again for the rest.")
    }
}
