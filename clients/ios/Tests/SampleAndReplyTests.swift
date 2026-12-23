import Foundation
import Testing
@testable import Mxr

struct ReplyAddressingTests {
    private let me = "bk@studio.example"
    private let alias = "hello@studio.example"

    @MainActor
    @Test func pendingRecipientsSurviveSendAndCloseWithoutReturn() {
        let model = ComposeModel()
        model.to = ["Pat <pat@studio.example>"]
        model.pendingTo = " another@studio.example, "
        model.pendingCc = " Sam <sam@studio.example>;"
        model.pendingBcc = "private@studio.example"
        model.commitRecipients()
        #expect(model.to == ["Pat <pat@studio.example>", "another@studio.example"])
        #expect(model.cc == ["Sam <sam@studio.example>"])
        #expect(model.bcc == ["private@studio.example"])
        #expect(model.pendingTo.isEmpty)
        #expect(model.pendingCc.isEmpty)
        #expect(model.pendingBcc.isEmpty)

        model.pendingTo = "PAT@studio.example"
        model.pendingCc = "incomplete"
        model.commitRecipients()
        #expect(model.to.count == 2)
        #expect(model.allRecipients.filter { !ComposeAddress.isValid($0) } == ["incomplete"])
    }

    private func row(sender: String, to: [String], cc: [String] = [], subject: String = "Plan") -> MxrMessageRow {
        MxrMessageRow(
            id: "m1",
            account_id: "acct",
            thread_id: "t1",
            sender: "Sender",
            sender_detail: sender,
            subject: subject,
            snippet: "",
            date: Date(),
            to: to.map { MxrAddress(email: $0) },
            cc: cc.map { MxrAddress(email: $0) }
        )
    }

    @Test func replyGoesToTheSender() {
        let addressing = ReplyAddressing(kind: "reply", message: row(sender: "pat@studio.example", to: [me, "wendy@platform.example"]), ownAddresses: [me])
        #expect(addressing.to == ["pat@studio.example"])
        #expect(addressing.cc.isEmpty)
        #expect(addressing.subject == "Re: Plan")
    }

    @Test func replyAllCopiesEveryoneButMe() {
        let message = row(sender: "pat@studio.example", to: [me, "wendy@platform.example"], cc: ["PAT@studio.example", "ops@platform.example"])
        let addressing = ReplyAddressing(kind: "reply_all", message: message, ownAddresses: [me])
        #expect(addressing.to == ["pat@studio.example"])
        #expect(addressing.cc == ["wendy@platform.example", "ops@platform.example"])
    }

    @Test func replyToMyOwnMessageGoesToItsRecipients() {
        let addressing = ReplyAddressing(kind: "reply", message: row(sender: "BK <\(me)>", to: ["maya@family.example"]), ownAddresses: [me])
        #expect(addressing.to == ["maya@family.example"])
    }

    @Test func ownSentFromAnAliasTreatsTheAliasAsMe() {
        let message = row(sender: alias, to: [me, "maya@family.example"])
        let addressing = ReplyAddressing(kind: "reply_all", message: message, ownAddresses: [me, alias])
        #expect(addressing.to == ["maya@family.example"])
        #expect(addressing.cc.isEmpty)
    }

    @Test func ownSentIgnoresReplyToHeader() {
        let message = row(sender: me, to: ["maya@family.example"])
        let addressing = ReplyAddressing(
            kind: "reply_all",
            message: message,
            replyTo: [MxrAddress(email: "noreply@list.example")],
            ownAddresses: [me, alias]
        )
        #expect(addressing.to == ["maya@family.example"])
        #expect(addressing.cc.isEmpty)
    }

    @Test func ownSentFallsBackToNonOwnedCcThenOriginalToThenFrom() {
        let ccFallback = row(sender: me, to: [me], cc: ["alice@studio.example", "bob@studio.example"])
        let replyCc = ReplyAddressing(kind: "reply", message: ccFallback, ownAddresses: [me, alias])
        #expect(replyCc.to == ["alice@studio.example", "bob@studio.example"])
        #expect(replyCc.cc.isEmpty)

        let replyAllCc = ReplyAddressing(kind: "reply_all", message: ccFallback, ownAddresses: [me, alias])
        #expect(replyAllCc.to == ["alice@studio.example", "bob@studio.example"])
        #expect(replyAllCc.cc.isEmpty)

        let selfToOnly = row(sender: me, to: [me, alias])
        let replySelfTo = ReplyAddressing(kind: "reply", message: selfToOnly, ownAddresses: [me, alias])
        #expect(replySelfTo.to == [me, alias])
        #expect(replySelfTo.cc.isEmpty)

        let selfCcOnly = row(sender: me, to: [], cc: [me])
        let replySelfFrom = ReplyAddressing(kind: "reply_all", message: selfCcOnly, ownAddresses: [me, alias])
        #expect(replySelfFrom.to == [me])
        #expect(replySelfFrom.cc.isEmpty)

        let emptyRecipients = row(sender: me, to: [])
        let replyEmpty = ReplyAddressing(kind: "reply", message: emptyRecipients, ownAddresses: [me])
        #expect(replyEmpty.to == [me])
        #expect(replyEmpty.cc.isEmpty)
    }

    @Test func notOwnSentUsesReplyToHeader() {
        let message = row(sender: "agent@support.example", to: [me, "other@studio.example"])
        let addressing = ReplyAddressing(
            kind: "reply",
            message: message,
            replyTo: [MxrAddress(name: "Desk", email: "desk@support.example")],
            ownAddresses: [me, alias]
        )
        #expect(addressing.to == ["desk@support.example"])
        #expect(addressing.cc.isEmpty)
    }

    @Test func notOwnSentReplyAllExcludesOwnedAddressesAndTheTo() {
        let message = row(
            sender: "author@x.example",
            to: [me, "other@x.example", "list@lists.example"],
            cc: [alias, "third@x.example", "author@x.example"]
        )
        let addressing = ReplyAddressing(
            kind: "reply_all",
            message: message,
            replyTo: [MxrAddress(email: "list@lists.example")],
            ownAddresses: [me, alias]
        )
        #expect(addressing.to == ["list@lists.example"])
        #expect(addressing.cc == ["other@x.example", "third@x.example", "author@x.example"])
    }

    @Test func notOwnSentKeepsOwnedReplyToAndFallsBackOnBlankReplyTo() {
        let message = row(sender: "agent@support.example", to: [me])
        let ownedReplyTo = ReplyAddressing(
            kind: "reply",
            message: message,
            replyTo: [MxrAddress(email: me)],
            ownAddresses: [me]
        )
        #expect(ownedReplyTo.to == [me])

        let blankReplyTo = ReplyAddressing(
            kind: "reply",
            message: message,
            replyTo: [MxrAddress(email: "  ")],
            ownAddresses: [me]
        )
        #expect(blankReplyTo.to == ["agent@support.example"])
    }

    @Test func bodyMetadataReplyToRoundTripsAndStaysOptional() throws {
        let payload = """
        {
          "message_id": "m1",
          "text_plain": "Hello",
          "text_html": null,
          "attachments": [],
          "metadata": {
            "reply_to": [{"name": "Support Desk", "email": "desk@example.com"}]
          }
        }
        """.data(using: .utf8)!
        let decoded = try JSONDecoder().decode(MxrMessageBody.self, from: payload)
        #expect(decoded.metadata?.reply_to == [MxrAddress(name: "Support Desk", email: "desk@example.com")])

        let reencoded = try JSONEncoder().encode(decoded)
        let roundTripped = try JSONDecoder().decode(MxrMessageBody.self, from: reencoded)
        #expect(roundTripped.metadata?.reply_to == [MxrAddress(name: "Support Desk", email: "desk@example.com")])

        let legacy = """
        {
          "message_id": "m2",
          "text_plain": "Older cache",
          "text_html": null,
          "attachments": []
        }
        """.data(using: .utf8)!
        let legacyDecoded = try JSONDecoder().decode(MxrMessageBody.self, from: legacy)
        #expect(legacyDecoded.metadata == nil)
    }

    @Test @MainActor func storeScopesOwnedAddressesToTheMessageAccount() {
        let store = AppStore()
        store.enterSampleMode()
        let workOwned = store.ownedAddresses(for: SampleMailboxProvider.workAccountID)
        #expect(workOwned == ["bk@studio.example", "hello@studio.example"])

        let personalOwned = store.ownedAddresses(for: SampleMailboxProvider.personalAccountID)
        #expect(personalOwned == ["bk@personal.example"])

        let fallbackOwned = store.ownedAddresses(for: "")
        #expect(fallbackOwned == ["bk@studio.example", "hello@studio.example", "bk@personal.example"])
    }


    @Test func comparingRecipientsIgnoresLabelsCaseAndOrderButPreservesCc() {
        let recipients = DraftReplyRecipients(to: ["Sam <sam@example.com>", "pat@example.com"], cc: ["amy@example.com"])
        #expect(recipients.matches(to: ["Pat@example.com", "sam@example.com"], cc: ["Amy <amy@example.com>"]))
        #expect(!recipients.matches(to: ["amy@example.com", "sam@example.com"], cc: ["pat@example.com"]))
    }
    @Test func forwardLeavesRecipientsEmptyAndKeepsOnePrefix() {
        let addressing = ReplyAddressing(kind: "forward", message: row(sender: "pat@studio.example", to: [me]), ownAddresses: [me])
        #expect(addressing.to.isEmpty)
        #expect(addressing.subject == "Fwd: Plan")
        #expect(ReplyAddressing.subject("Re: Plan", kind: "reply") == "Re: Plan")
        #expect(ReplyAddressing.subject("FW: Plan", kind: "forward") == "FW: Plan")
        #expect(ReplyAddressing.subject("  ", kind: "reply") == "")
    }
}

struct SampleMailboxLensTests {
    private func threads(_ lensKind: String, _ labelID: String? = nil, query: String? = nil) -> [String] {
        SampleMailboxProvider.mailbox(lensKind: lensKind, labelID: labelID, savedQuery: query)
            .mailbox.groups.flatMap(\.rows).map(\.thread_id)
    }

    @Test func eachLensShowsItsOwnRows() {
        #expect(threads("inbox").count == 4)
        #expect(Set(threads("starred")) == ["thr-wendy-api", "thr-maya-visit"])
        #expect(threads("label", "lbl-receipts") == ["thr-inv-2847"])
        #expect(Set(threads("label", "lbl-work")) == ["thr-pat-rustconf", "thr-wendy-api", "thr-inv-2847"])
        #expect(threads("label", "lbl-family") == ["thr-maya-visit"])
        #expect(threads("category", "cat-travel") == ["thr-maya-visit"])
        #expect(threads("category", "cat-money") == ["thr-inv-2847"])
        #expect(Set(threads("all_mail")) == Set(threads("inbox")))
        #expect(threads("label", "lbl-unknown").isEmpty)
    }

    @Test func trashAndSpamHoldTheirOwnMessages() {
        let trash = threads("trash", "lbl-trash")
        let spam = threads("spam", "lbl-spam")
        #expect(trash.count == 2)
        #expect(spam.count == 2)
        #expect(threads("label", "lbl-trash") == trash)
        #expect(threads("label", "lbl-spam") == spam)
        #expect(Set(trash).isDisjoint(with: threads("inbox")))
        #expect(Set(spam).isDisjoint(with: threads("all_mail")))
        #expect(Set(trash).isDisjoint(with: spam))
    }

    @Test func sentRowsComeFromTheUserAndNameTheirRecipients() {
        let rows = SampleMailboxProvider.mailbox(lensKind: "sent", labelID: "lbl-sent", savedQuery: nil).mailbox.groups.flatMap(\.rows)
        #expect(rows.count == 3)
        #expect(rows.allSatisfy { $0.sender == "You" && !$0.to.isEmpty })
        #expect(threads("label", "lbl-sent") == rows.map(\.thread_id))
    }

    @Test func accountScopeFiltersRows() {
        let personal = SampleMailboxProvider.mailbox(lensKind: "inbox", labelID: nil, savedQuery: nil, accountID: SampleMailboxProvider.personalAccountID)
        #expect(personal.mailbox.groups.flatMap(\.rows).map(\.thread_id) == ["thr-maya-visit"])
    }

    @Test func savedSearchesFilterBySampleQuery() {
        #expect(threads("saved_search", "Invoices this year", query: "subject:invoice newer_than:365d") == ["thr-inv-2847"])
        #expect(threads("saved_search", "From Pat", query: "from:pat@studio.example has:attachment") == ["thr-pat-rustconf"])
        #expect(threads("saved_search", "Unknown", query: nil).isEmpty)
    }

    @Test func countsMatchTheRows() {
        let page = SampleMailboxProvider.mailbox(lensKind: "starred", labelID: nil, savedQuery: nil).mailbox
        #expect(page.counts.total == 2)
        #expect(page.counts.unread == 1)
        let sidebar = SampleMailboxProvider.mailboxInbox().sidebar?.sections.flatMap(\.items) ?? []
        for (id, kind, labelID) in [("trash", "trash", "lbl-trash"), ("spam", "spam", "lbl-spam"), ("sent", "sent", "lbl-sent"), ("lbl-work", "label", "lbl-work")] {
            let item = sidebar.first { $0.id == id }
            let total = SampleMailboxProvider.mailbox(lensKind: kind, labelID: labelID, savedQuery: nil).mailbox.counts.total
            #expect(item.map { UInt64($0.total) } == total, "\(id)")
        }
    }

    @Test func trashedAndSpamThreadsOpenTheirOwnMessage() {
        let spam = SampleMailboxProvider.thread(for: "thr-spam-prize")
        #expect(spam.messages.count == 1)
        #expect(spam.thread.subject == "You were picked for a $500 gift card")
        #expect(spam.summary == nil)
        #expect(SampleMailboxProvider.thread(for: "thr-maya-visit").messages.first?.sender == "Maya Ortiz")
        #expect(SampleMailboxProvider.thread(for: "thr-pat-rustconf").messages.count == 2)
    }

    @Test func sampleDraftsAndSnoozedMailAreNotEmpty() {
        let drafts = SampleMailboxProvider.drafts()
        #expect(drafts.count == 2)
        #expect(drafts.allSatisfy { !SampleMailboxProvider.draftBody(id: $0.id).isEmpty })
        let sidebar = SampleMailboxProvider.mailboxInbox().sidebar?.sections.flatMap(\.items) ?? []
        #expect(sidebar.first { $0.id == "drafts" }?.total == UInt32(drafts.count))

        let snoozed = SampleMailboxProvider.snoozed()
        #expect(snoozed.count == 2)
        for item in snoozed {
            let thread = SampleMailboxProvider.thread(for: item.thread_id ?? "")
            #expect(thread.thread.subject == item.subject, "\(item.message_id)")
            #expect(thread.messages.map(\.id) == [item.message_id])
            #expect(item.wake_at > Date())
            #expect(!SampleMailboxProvider.inboxRows().contains { $0.thread_id == item.thread_id })
        }
    }
}

struct SampleSnoozePresetTests {
    private var calendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "Europe/London") ?? .gmt
        return calendar
    }

    private func date(_ day: Int, _ hour: Int) -> Date {
        calendar.date(from: DateComponents(year: 2026, month: 12, day: day, hour: hour)) ?? Date()
    }

    @Test func wakeTimesMatchTheirLabels() {
        let presets = SampleMailboxProvider.snoozePresets(now: date(17, 10), calendar: calendar)
        let byID = Dictionary(uniqueKeysWithValues: presets.map { ($0.id, $0.wakeAt) })
        #expect(byID["later_today"] == date(17, 18))
        #expect(byID["tonight"] == date(17, 21))
        #expect(byID["tomorrow"] == date(18, 8))
        #expect(byID["weekend"] == date(19, 9))
        #expect(byID["next_week"] == date(21, 8))
    }

    @Test func pastPresetsAreDropped() {
        let presets = SampleMailboxProvider.snoozePresets(now: date(17, 22), calendar: calendar)
        #expect(!presets.contains { $0.id == "later_today" || $0.id == "tonight" })
        #expect(presets.allSatisfy { $0.wakeAt > date(17, 22) })
    }
}

struct PrefetchTargetTests {
    @Test func targetsFollowHomePeopleThenTodoOrderWithoutRepeats() {
        let now = SampleMailboxProvider.nowData()
        let messages = SampleMailboxProvider.messages()
        let todos = SampleMailboxProvider.todos()
        let targets = AppStore.prefetchTargets(now: now, messages: messages, todos: todos)
        let ids = targets.map(\.threadID)
        #expect(!ids.isEmpty)
        #expect(Set(ids).count == ids.count)
        #expect(ids.first == now.people.rows.first?.row.thread_id)
    }

    @Test func targetsStopAtTheLimit() {
        let targets = AppStore.prefetchTargets(
            now: SampleMailboxProvider.nowData(),
            messages: SampleMailboxProvider.messages(),
            todos: SampleMailboxProvider.todos(),
            limit: 2
        )
        #expect(targets.count == 2)
    }

    @Test func noDataMeansNoTargets() {
        #expect(AppStore.prefetchTargets(now: nil, messages: nil, todos: nil).isEmpty)
    }
}

@MainActor
struct SwipeLayoutTests {
    private func action(_ id: String) -> MXSwipeAction {
        MXSwipeAction(id: id, title: id, glyph: .doneHere, tone: .signal) {}
    }

    private var all: [SwipeVerb: MXSwipeAction] {
        [.read: action("read"), .pin: action("pin"), .done: action("done"), .replyLater: action("later")]
    }

    @Test func defaultsMatchTheSpecTable() {
        let edges = SwipeList.person.defaultLayout.edges(all)
        #expect(edges.leading?.short.id == "read")
        #expect(edges.leading?.long?.id == "pin")
        #expect(edges.trailing?.short.id == "done")
        #expect(edges.trailing?.long?.id == "later")
    }

    @Test func aMissingShortVerbPromotesTheLongOne() {
        var available = all
        available[.read] = nil
        let edges = SwipeList.person.defaultLayout.edges(available)
        #expect(edges.leading?.short.id == "pin")
        #expect(edges.leading?.long == nil)
    }

    @Test func aVerbIsUsedOnlyOnce() {
        let layout = SwipeLayout(leadingShort: .done, leadingLong: .none, trailingShort: .done, trailingLong: .pin)
        let edges = layout.edges(all)
        #expect(edges.leading?.short.id == "done")
        #expect(edges.trailing?.short.id == "pin")
        #expect(edges.trailing?.long == nil)
    }

    @Test func rawRoundTripsAndRejectsVerbsFromAnotherList() {
        let layout = SwipeLayout(leadingShort: .star, leadingLong: .none, trailingShort: .snooze, trailingLong: .done)
        #expect(SwipeLayout(raw: layout.raw, list: .mail) == layout)
        let mixed = SwipeLayout(raw: "pin,none,done,snooze", list: .mail)
        #expect(mixed.leadingShort == SwipeList.mail.defaultLayout.leadingShort)
        #expect(mixed.trailingLong == .snooze)
        #expect(SwipeLayout(raw: "garbage", list: .person) == SwipeList.person.defaultLayout)
        #expect(SwipeLayout(raw: nil, list: .mail) == SwipeList.mail.defaultLayout)
    }

    @Test func noneEverywhereMeansNoSwipes() {
        let layout = SwipeLayout(leadingShort: .none, leadingLong: .none, trailingShort: .none, trailingLong: .none)
        let edges = layout.edges(all)
        #expect(edges.leading == nil)
        #expect(edges.trailing == nil)
    }
}

struct RangeSelectionTests {
    private let ids = ["a", "b", "c", "d"]
    private var frames: [String: CGRect] {
        Dictionary(uniqueKeysWithValues: ids.enumerated().map { ($1, CGRect(x: 0, y: CGFloat($0) * 60, width: 300, height: 60)) })
    }

    @Test func findsTheRowUnderTheFinger() {
        #expect(MXRangeSelection.index(at: 10, ids: ids, frames: frames) == 0)
        #expect(MXRangeSelection.index(at: 130, ids: ids, frames: frames) == 2)
        #expect(MXRangeSelection.index(at: 400, ids: ids, frames: frames) == nil)
    }

    @Test func selectsEveryRowBetweenAnchorAndFingerInBothDirections() {
        let range = MXRangeSelection(anchor: 1, base: [])
        #expect(range.selection(to: 3, ids: ids) == ["b", "c", "d"])
        #expect(range.selection(to: 0, ids: ids) == ["a", "b"])
    }

    @Test func keepsWhatWasSelectedBefore() {
        let range = MXRangeSelection(anchor: 2, base: ["a"])
        #expect(range.selection(to: 2, ids: ids) == ["a", "c"])
        #expect(range.selection(to: 9, ids: ids) == ["a"])
    }
}

struct RowAccessibilityTests {
    @Test func partsEndingInPunctuationAreNotDoubled() {
        #expect(MailThreadRowModel.sentences(["Pat", "Unread", "Can you confirm by Friday?", "Thanks.", "2h ago"]) == "Pat. Unread. Can you confirm by Friday? Thanks. 2h ago")
        #expect(MailThreadRowModel.sentences([]) == "")
    }
}
