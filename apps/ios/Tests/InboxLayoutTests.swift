import Foundation
import Testing
@testable import Mxr

struct InboxLayoutTests {
    @Test func inboxKeepsTheSubjectAndCleansOnlyThePreview() {
        let source = MxrMessageRow(
            id: "m1", account_id: "a", thread_id: "t", sender: "Lee", subject: "Report",
            snippet: " Report\n   The  dates\tchanged.  ", date: .now, unread: true,
            message_count: 2, participants: [
                MxrAddress(name: "Lee", email: "lee@example.com"),
                MxrAddress(name: "LEE", email: "lee@example.com")
            ]
        )
        let row = MailThreadRowModel(row: source, lensKind: "inbox", showSnippet: true, readOverride: nil, starOverride: nil)
        #expect(row.primary == "Lee")
        #expect(row.count == 2)
        #expect(row.secondary == "Report")
        #expect(row.preview == "The dates changed.")
        #expect(row.with(starred: true).preview == row.preview)
        let privateRow = MailThreadRowModel(row: source, lensKind: "inbox", showSnippet: false, readOverride: nil, starOverride: nil)
        #expect(privateRow.preview == nil)
        #expect(!privateRow.accessibilityText.contains("dates"))
        #expect(MailThreadRowModel.inboxPreview("Report", subject: "Report") == nil)
        #expect(MailThreadRowModel.inboxPreview("   \n ", subject: "Report") == nil)
        #expect(MailThreadRowModel.inboxPreview("Reported", subject: "Report") == "Reported")
        #expect(MailThreadRowModel.inboxPreview("Report the error", subject: "Report") == "Report the error")
        #expect(MailThreadRowModel.inboxPreview("Code 123456. It expires in 5 minutes.", subject: "Code 123456") == "It expires in 5 minutes.")
        #expect(MailThreadRowModel.inboxPreview("Lunch? How about noon?", subject: "Lunch?") == "How about noon?")
        #expect(MailThreadRowModel.inboxPreview("Version 1.2 ships Friday", subject: "Version 1") == "Version 1.2 ships Friday")
        #expect(MailThreadRowModel.inboxPreview("Report.", subject: "Report") == nil)
        let subject = "Your verification code is 123456"
        let code = "Your Acme verification code is 123456. It expires in 10 minutes."
        #expect(MailThreadRowModel.inboxPreview(code, subject: subject, sender: "Acme Login") == "It expires in 10 minutes.")
        #expect(MailThreadRowModel.inboxPreview(code, subject: subject, sender: "News") == code)
        #expect(MailThreadRowModel.inboxPreview("Notes Ten queries", subject: "Notes: ten queries", sender: "Notes") == "Ten queries")
    }

    @Test func inboxTimesDistinguishMessagesInTheSameHourAndAcrossMidnight() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try #require(TimeZone(secondsFromGMT: 0))
        let locale = Locale(identifier: "en_GB")
        let now = try #require(calendar.date(from: DateComponents(year: 2026, month: 12, day: 20, hour: 17, minute: 40)))
        func label(_ minutes: Int) -> String {
            MXDate.inbox(now.addingTimeInterval(Double(-minutes * 60)), now: now, calendar: calendar, locale: locale)
        }
        #expect(label(78) == "16:22")
        #expect(label(83) == "16:17")
        let midnight = calendar.startOfDay(for: now)
        #expect(MXDate.inbox(midnight.addingTimeInterval(-60), now: midnight, calendar: calendar, locale: locale) == "Sat")
    }

    @Test func inboxStarsOnlyTheLatestMessageAndClearsStarsAcrossFolders() throws {
        let data = Data(#"{"id":"new","account_id":"a","thread_id":"t","message_ids":["new","old"],"starred":true,"starred_message_ids":["old","sent"]}"#.utf8)
        let row = try JSONDecoder().decode(MxrMessageRow.self, from: data)
        let model = MailThreadRowModel(row: row, lensKind: "inbox", showSnippet: true, readOverride: nil, starOverride: nil)
        #expect(model.starTargets == ["old", "sent"])
        let cleared = model.with(starred: false)
        #expect(cleared.starTargets == ["new"])
        #expect(cleared.with(starred: true).starTargets == ["new"])
        #expect(cleared.messageIDs == ["new", "old"])
    }

    @MainActor @Test func theServerMustAcceptAStarBeforeTheInboxChanges() async throws {
        let host = "inbox-star.mxr.test"
        let credentials = MxrCredentials(serverURL: "https://\(host)", accessToken: "phone-1:secret", deviceName: "Test phone", clientID: "phone-1")
        let api = MxrAPIClient(credentials: credentials, protocolClasses: [StubURLProtocol.self])
        let store = AppStore(api: api, loadSavedCredentials: false)
        store.credentials = credentials
        let page = SampleMailboxProvider.mailboxInbox()
        let row = try #require(page.mailbox.groups.first?.rows.first)
        let model = MailThreadRowModel(row: row, lensKind: "inbox", showSnippet: true, readOverride: nil, starOverride: nil)
        let thread = row.thread_id
        store.mailboxCache["inbox"] = page
        for reply in [StubURLProtocol.Reply(status: 500, body: "{}"), .init(status: 200, body: #"{"ok":false}"#)] {
            StubURLProtocol.stub(host: host, reply)
            let accepted = await store.toggleStar(threadID: thread, messageIDs: model.starTargets, starred: !row.starred)
            #expect(!accepted)
            #expect(store.mailboxCache["inbox"]?.mailbox.groups.first?.rows.first?.starred == row.starred)
            #expect(store.activeToast?.glyphName == MXGlyph.warning.systemName)
        }
        StubURLProtocol.stub(host: host, .init(status: 200, body: #"{"ok":true}"#))
        let accepted = await store.toggleStar(threadID: thread, messageIDs: model.starTargets, starred: !row.starred)
        #expect(accepted)
        #expect(store.mailboxCache["inbox"]?.mailbox.groups.first?.rows.first?.starred == !row.starred)
        #expect(store.mailboxCache["inbox"]?.mailbox.groups.first?.rows.first?.starred_message_ids == model.starTargets)
        #expect(store.mailboxCache["inbox"]?.mailbox.counts.unread == page.mailbox.counts.unread)
        store.mailboxCache["starred"] = store.mailboxCache["inbox"]
        let starredLabel = store.mailboxKey(lensKind: "starred", labelID: "label-1")
        store.mailboxCache[starredLabel] = store.mailboxCache["inbox"]
        store.setThreadStarLocally(thread, starredIDs: [])
        #expect(store.mailboxCache["starred"]?.mailbox.groups.flatMap(\.rows).contains(where: { $0.thread_id == thread }) == false)
        #expect(store.mailboxCache[starredLabel]?.mailbox.groups.flatMap(\.rows).contains(where: { $0.thread_id == thread }) == false)
        #expect(store.mailboxCache["inbox"]?.mailbox.groups.first?.rows.first?.starred == false)
        #expect(store.mailboxCache["inbox"]?.mailbox.groups.first?.rows.first?.thread_id == thread)
    }

    @MainActor @Test func unreadCountChangesOnceAndOnlyAfterAReadSucceeds() async throws {
        let host = "inbox-read.mxr.test"
        let credentials = MxrCredentials(serverURL: "https://\(host)", accessToken: "test", deviceName: "Test phone")
        let api = MxrAPIClient(credentials: credentials, protocolClasses: [StubURLProtocol.self])
        let store = AppStore(api: api, loadSavedCredentials: false)
        store.credentials = credentials
        let page = SampleMailboxProvider.mailboxInbox()
        let firstUnread = page.mailbox.groups.flatMap(\.rows).first(where: \.unread)
        let row = try #require(firstUnread)
        let before = page.mailbox.counts
        store.mailboxCache["inbox"] = page
        StubURLProtocol.stub(host: host, .init(status: 200, body: #"{"ok":false}"#))
        let accepted = await store.toggleRead(messageIDs: row.allMessageIDs, read: true, threadID: row.thread_id)
        #expect(!accepted)
        #expect(store.mailboxCache["inbox"]?.mailbox.counts.unread == before.unread)
        #expect(store.activeToast?.glyphName == MXGlyph.warning.systemName)

        store.credentials = MxrCredentials(serverURL: "sample://local", accessToken: "sample", deviceName: "Test phone", isSampleMode: true)
        let read = await store.toggleRead(messageIDs: row.allMessageIDs, read: true, threadID: row.thread_id)
        #expect(read)
        store.setThreadReadLocally(row.thread_id, read: true)
        #expect(store.mailboxCache["inbox"]?.mailbox.counts.unread == before.unread - 1)
        store.setThreadReadLocally(row.thread_id, read: false)
        #expect(store.mailboxCache["inbox"]?.mailbox.counts.unread == before.unread)
        store.removeThreadsFromMailboxes([row.thread_id])
        #expect(store.mailboxCache["inbox"]?.mailbox.counts.total == before.total - 1)
        #expect(store.mailboxCache["inbox"]?.mailbox.counts.unread == before.unread - 1)
    }

    @MainActor @Test func anOfflineAccountOnlyShowsItsOwnSavedInbox() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let host = "inbox-account.mxr.test"
        let credentials = MxrCredentials(serverURL: "https://\(host)", accessToken: "test", deviceName: "Test phone")
        let api = MxrAPIClient(credentials: credentials, protocolClasses: [StubURLProtocol.self])
        let store = AppStore(api: api, cache: MxrCacheStore(directory: directory), loadSavedCredentials: false)
        store.credentials = credentials
        let both = SampleMailboxProvider.mailboxInbox()
        let first = try #require(both.mailbox.groups.first?.rows.first?.account_id)
        let scoped = SampleMailboxProvider.mailbox(lensKind: "inbox", labelID: nil, savedQuery: nil, accountID: first)
        #expect(scoped.mailbox.counts.total < both.mailbox.counts.total)
        for (account, page) in [(nil, both), (Optional(first), scoped)] {
            store.selectedAccountID = account
            let body = String(decoding: try MxrJSON.makeEncoder().encode(page), as: UTF8.self)
            StubURLProtocol.stub(host: host, .init(status: 200, body: body))
            let loaded = await store.loadMailbox(lensKind: "inbox")
            #expect(loaded?.mailbox.counts.total == page.mailbox.counts.total)
        }
        StubURLProtocol.stub(host: host, .init(status: 503, body: "{}"))
        store.selectedAccountID = "uncached"
        #expect(store.mailboxCache["inbox"] == nil)
        let missing = await store.loadMailbox(lensKind: "inbox")
        #expect(missing == nil)
        store.selectedAccountID = nil
        let all = await store.loadMailbox(lensKind: "inbox")
        #expect(all?.mailbox.counts.total == both.mailbox.counts.total)
        store.selectedAccountID = first
        let saved = await store.loadMailbox(lensKind: "inbox")
        #expect(saved?.mailbox.counts.total == scoped.mailbox.counts.total)
        #expect(saved?.mailbox.groups.flatMap(\.rows).allSatisfy { $0.account_id == first } == true)
    }

    @MainActor @Test func anInboxRefreshCoversThePagesAlreadyInView() async throws {
        let host = "inbox-pages.mxr.test"
        let credentials = MxrCredentials(serverURL: "https://\(host)", accessToken: "test", deviceName: "Test phone")
        let api = MxrAPIClient(credentials: credentials, protocolClasses: [StubURLProtocol.self])
        let store = AppStore(api: api, loadSavedCredentials: false)
        store.credentials = credentials
        let inbox = SampleMailboxProvider.mailboxInbox()
        let one = try #require(inbox.mailbox.groups.first?.rows.first)
        let group = MxrMessageGroup(id: "many", label: "Recent", rows: Array(repeating: one, count: 83))
        let page = MxrMailboxPage(
            lensLabel: "Inbox", view: "threads", counts: .init(unread: 0, total: 83),
            has_more: false, groups: [group]
        )
        store.mailboxCache["inbox"] = MxrMailboxResponse(sidebar: inbox.sidebar, mailbox: page)
        StubURLProtocol.stub(host: host, .init(status: 503, body: "{}"))
        let kept = await store.loadMailbox(lensKind: "inbox")
        #expect(kept?.mailbox.groups.first?.rows.count == 83)
        #expect(StubURLProtocol.seen(host: host).last?.url?.query?.contains("limit=83") == true)
    }

    @MainActor @Test func readOnlyInboxDoesNotSubmitChanges() async {
        let host = "inbox-no-triage.mxr.test"
        let credentials = MxrCredentials(serverURL: "https://\(host)", accessToken: "test", deviceName: "Test phone", capabilities: ["mail_read"])
        let api = MxrAPIClient(credentials: credentials, protocolClasses: [StubURLProtocol.self])
        let store = AppStore(api: api, loadSavedCredentials: false)
        store.credentials = credentials
        let read = await store.toggleRead(messageIDs: ["m"], read: true, threadID: "t")
        let star = await store.toggleStar(threadID: "t", messageIDs: ["m"], starred: true)
        #expect(!read && !star)
        #expect(StubURLProtocol.seen(host: host).isEmpty)
    }

    private func withDefaults(_ check: (UserDefaults) -> Void) throws {
        let suite = "test.mxr.layout.\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        check(defaults)
    }

    @Test func existingInstallKeepsPeopleAndTheSixTiles() throws {
        try withDefaults { defaults in
            let layout = InboxLayout(defaults: defaults)
            #expect(layout.showsModes)
            #expect(!layout.opensInbox)
            #expect(layout.tiles == [.people, .todo, .updates, .reading, .archive, .arrivals])
            #expect(layout.firstMailbox == .inbox)
            #expect(layout.path(to: InboxShortcut.inbox.route) == [.mailbox(lensKind: "inbox", title: "Inbox")])
        }
    }

    @Test func turningModesOffAndBackOnRestoresTheSavedLayout() throws {
        try withDefaults { defaults in
            var layout = InboxLayout(defaults: defaults)
            layout.move(from: IndexSet(integer: 6), to: 1)
            #expect(layout.tiles == [.people, .inbox, .todo, .updates, .reading, .archive])
            #expect(layout.firstMailbox == .arrivals)
            layout.showsModes = false
            layout.save(to: defaults)

            var reopened = InboxLayout(defaults: defaults)
            #expect(reopened.opensInbox)
            #expect(reopened.tiles.isEmpty)
            #expect(reopened.firstMailbox == .inbox)
            #expect(reopened.path(to: InboxShortcut.inbox.route).isEmpty)
            #expect(reopened.path(to: .settings) == [.settings])
            #expect(reopened.replacesWithInbox(.messages))
            #expect(reopened.replacesWithInbox(InboxShortcut.inbox.route))
            #expect(!reopened.replacesWithInbox(.inboxLayout))
            #expect(!reopened.replacesWithInbox(.thread(threadID: "a")))
            #expect(!reopened.replacesWithInbox(.mailbox(lensKind: "starred", title: "Starred")))
            reopened.showsModes = true
            #expect(reopened.order == layout.order)
            #expect(!reopened.opensInbox)
            reopened.resetOrder()
            #expect(reopened.order == InboxShortcut.allCases)
        }
    }

    @Test func dateOrderAndTileOrderAreIndependent() throws {
        try withDefaults { defaults in
            var layout = InboxLayout(defaults: defaults)
            layout.putInboxFirst()
            #expect(layout.tiles.first == .inbox)
            #expect(!layout.opensInbox)
            layout.startsByDate = true
            layout.save(to: defaults)
            let reopened = InboxLayout(defaults: defaults)
            #expect(reopened.opensInbox)
            #expect(reopened.tiles.first == .inbox)
            #expect(reopened.path(to: .messages) == [.messages])
            #expect(!reopened.replacesWithInbox(.messages))
            #expect(reopened.replacesWithInbox(InboxShortcut.inbox.route))
            #expect(reopened.path(to: InboxShortcut.inbox.route).isEmpty)
            #expect(reopened.tiles + [reopened.firstMailbox] == layout.order)
        }
    }

    @Test func handlesOldUnknownAndDuplicateItemsWithoutLosingMailboxes() throws {
        try withDefaults { defaults in
            defaults.set(["order": ["inbox", "retired", "reading", "inbox"]], forKey: InboxLayout.defaultsKey)
            let layout = InboxLayout(defaults: defaults)
            #expect(layout.order == [.inbox, .reading, .people, .todo, .updates, .archive, .arrivals])
            defaults.set("damaged", forKey: InboxLayout.defaultsKey)
            #expect(InboxLayout(defaults: defaults).order == InboxShortcut.allCases)
        }
    }
}
