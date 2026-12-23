import Foundation
import Testing
@testable import Mxr

@MainActor
struct MailboxLensTests {
    static let serverMailboxLensKinds: Set<String> = [
        "inbox", "all_mail", "starred", "label", "category", "saved_search", "subscription"
    ]
    static let serverLensParameter: [String: String] = [
        "label": "label_id",
        "category": "category_id",
        "saved_search": "saved_search"
    ]

    static func serverSidebar(starredLabel: Bool) throws -> MxrSidebarPayload {
        let starred = starredLabel
            ? #"{"id":"starred","label":"Starred","unread":0,"total":3,"active":false,"lens":{"kind":"label","labelId":"acct1-starred"}}"#
            : #"{"id":"starred","label":"Starred","unread":0,"total":3,"active":false,"lens":{"kind":"starred"}}"#
        let json = """
        {"sections":[{"id":"system","title":"System","items":[
          {"id":"inbox","label":"Inbox","unread":4,"total":40,"active":true,"lens":{"kind":"inbox","labelId":null}},
          \(starred),
          {"id":"sent","label":"Sent","unread":0,"total":12,"active":false,"lens":{"kind":"label","labelId":"acct1-sent"}},
          {"id":"drafts","label":"Drafts","unread":0,"total":1,"active":false,"lens":{"kind":"label","labelId":"acct1-drafts"}},
          {"id":"spam","label":"Spam","unread":2,"total":2,"active":false,"lens":{"kind":"label","labelId":"acct1-spam"}},
          {"id":"trash","label":"Trash","unread":0,"total":9,"active":false,"lens":{"kind":"label","labelId":"acct1-trash"}},
          {"id":"all-mail","label":"All Mail","unread":4,"total":300,"active":false,"lens":{"kind":"all_mail"}},
          {"id":"subscriptions","label":"Subscriptions","unread":0,"total":5,"active":false,"lens":{"kind":"subscription"}}
        ]}]}
        """
        return try JSONDecoder().decode(MxrSidebarPayload.self, from: Data(json.utf8))
    }

    static func serverQuery(for route: AppRoute) throws -> [String: String]? {
        guard case .mailbox(let lensKind, _, let labelID, _) = route, MailboxFeed(lensKind: lensKind) == .mailbox else {
            return nil
        }
        let items = try MxrAPIClient.mailboxQuery(lensKind: lensKind, labelID: labelID, accountID: "acct1")
        return Dictionary(uniqueKeysWithValues: items.map { ($0.name, $0.value ?? "") })
    }

    @Test(arguments: [false, true])
    func everyBoxesMailboxLoadsWithARequestTheServerAccepts(starredLabel: Bool) throws {
        let entries = BoxesSheet.mailboxEntries(sidebar: try Self.serverSidebar(starredLabel: starredLabel))
        #expect(entries.map(\.id) == [
            "inbox", "starred", "snoozed", "reply_later", "drafts", "sent", "all_mail", "spam", "trash", "subscriptions"
        ])
        for entry in entries {
            switch entry.route {
            case .subscriptions:
                continue
            case .mailbox(let lensKind, _, _, _):
                guard let query = try Self.serverQuery(for: entry.route) else {
                    #expect(["drafts", "snoozed", "reply_later"].contains(lensKind), "\(entry.id) skips the mailbox endpoint")
                    continue
                }
                let kind = try #require(query["lens_kind"])
                #expect(Self.serverMailboxLensKinds.contains(kind), "\(entry.id) sends lens_kind=\(kind)")
                let required = Self.serverLensParameter[kind]
                for parameter in ["label_id", "category_id", "saved_search"] {
                    if parameter == required {
                        #expect(!(query[parameter] ?? "").isEmpty, "\(entry.id) needs \(parameter)")
                    } else {
                        #expect(query[parameter] == nil, "\(entry.id) sends an unused \(parameter)")
                    }
                }
                #expect(query["account"] == "acct1")
            default:
                Issue.record("\(entry.id) routes somewhere unexpected")
            }
        }
    }

    @Test func systemFoldersUseTheirServerLabel() throws {
        let entries = BoxesSheet.mailboxEntries(sidebar: try Self.serverSidebar(starredLabel: true))
        func query(_ id: String) throws -> [String: String]? {
            try Self.serverQuery(for: try #require(entries.first { $0.id == id }).route)
        }
        #expect(try query("sent") == ["lens_kind": "label", "label_id": "acct1-sent", "view": "threads", "limit": "50", "offset": "0", "account": "acct1"])
        #expect(try query("trash")?["label_id"] == "acct1-trash")
        #expect(try query("spam")?["label_id"] == "acct1-spam")
        #expect(try query("starred")?["lens_kind"] == "label")
        #expect(try query("starred")?["label_id"] == "acct1-starred")
        #expect(try query("all_mail")?["lens_kind"] == "all_mail")
        #expect(try query("inbox")?["lens_kind"] == "inbox")
        #expect(try query("drafts") == nil)
        #expect(try query("snoozed") == nil)
        #expect(try query("reply_later") == nil)
    }

    @Test func foldersTheServerDoesNotNameAreHidden() throws {
        let entries = BoxesSheet.mailboxEntries(sidebar: nil)
        #expect(!entries.contains { ["sent", "spam", "trash"].contains($0.id) })
        let starred = try #require(entries.first { $0.id == "starred" })
        #expect(try Self.serverQuery(for: starred.route)?["lens_kind"] == "starred")
        #expect(throws: MxrAPIError.self) {
            try MxrAPIClient.mailboxQuery(lensKind: "sent", labelID: nil)
        }
    }

    @Test func dedicatedFeedsMatchTheWebPages() {
        #expect(MailboxFeed(lensKind: "drafts") == .drafts)
        #expect(MailboxFeed(lensKind: "snoozed") == .snoozed)
        #expect(MailboxFeed(lensKind: "reply_later") == .replyLater)
        #expect(MailboxFeed(lensKind: "sent") == .mailbox)
    }

    @Test func sampleSidebarListsEveryFolder() {
        let entries = BoxesSheet.mailboxEntries(sidebar: SampleMailboxProvider.mailboxInbox().sidebar)
        #expect(entries.contains { $0.id == "sent" })
        #expect(entries.contains { $0.id == "spam" })
        #expect(entries.contains { $0.id == "trash" })
    }
}
