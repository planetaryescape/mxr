import Foundation

extension SampleMailboxProvider {
    public static func drafts(now: Date = Date()) -> [MxrDraftSummary] {
        [
            MxrDraftSummary(
                id: "draft-sample-rustconf",
                account_id: workAccountID,
                subject: "Re: RustConf 2026 invite",
                recipients: ["pat@studio.example"],
                updated_at: now.addingTimeInterval(-40 * 60)
            ),
            MxrDraftSummary(
                id: "draft-sample-visit",
                account_id: personalAccountID,
                subject: "Weekend plans",
                recipients: ["maya@family.example"],
                updated_at: now.addingTimeInterval(-26 * 60 * 60)
            )
        ]
    }

    public static func draftBody(id: String) -> String {
        switch id {
        case "draft-sample-rustconf":
            return "Hi Pat,\n\nThanks for sorting the ticket and hotel. I can confirm by Friday. I will send the travel dates tomorrow.\n\nBK"
        case "draft-sample-visit":
            return "Hi Maya,\n\nSaturday works for us. Shall we meet at the park at ten?\n\nBK"
        default:
            return ""
        }
    }

    public static func snoozed(now: Date = Date()) -> [MxrSnoozedItem] {
        let wakeDelays: [String: TimeInterval] = [
            "msg-snoozed-dentist": 20 * 60 * 60,
            "msg-snoozed-renewal": 3 * 24 * 60 * 60
        ]
        return snoozedRows(now: now).map { row in
            MxrSnoozedItem(
                message_id: row.id,
                thread_id: row.thread_id,
                account_id: row.account_id,
                subject: row.subject,
                sender: row.sender,
                wake_at: now.addingTimeInterval(wakeDelays[row.id] ?? 24 * 60 * 60)
            )
        }
    }

    static func snoozedRows(now: Date = Date()) -> [MxrMessageRow] {
        [
            MxrMessageRow(
                id: "msg-snoozed-dentist",
                account_id: personalAccountID,
                thread_id: "thr-snoozed-dentist",
                sender: "Brightsmile Dental",
                sender_detail: "hello@brightsmile.example",
                subject: "Time to book your check-up",
                snippet: "It has been six months since your last visit. Reply to pick a time that suits you.",
                date: now.addingTimeInterval(-2 * 24 * 60 * 60),
                message_count: 1,
                message_ids: ["msg-snoozed-dentist"]
            ),
            MxrMessageRow(
                id: "msg-snoozed-renewal",
                account_id: workAccountID,
                thread_id: "thr-snoozed-renewal",
                sender: "Northwind Hosting",
                sender_detail: "billing@northwind.example",
                subject: "Your domain renews next month",
                snippet: "studio.example renews on 18 January. No action is needed if your card is up to date.",
                date: now.addingTimeInterval(-3 * 24 * 60 * 60),
                message_count: 1,
                message_ids: ["msg-snoozed-renewal"]
            )
        ]
    }
}
