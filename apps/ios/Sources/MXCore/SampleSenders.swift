import Foundation

public enum SampleSenders {
    public static func profile(email: String, name: String?) -> MxrSenderProfile? {
        let key = email.lowercased()
        let rows = (SampleMailboxProvider.mailboxInbox().mailbox.groups.flatMap(\.rows))
            .filter { ($0.sender_detail ?? $0.sender).lowercased().contains(key) || $0.sender.lowercased() == name?.lowercased() }
        let iso = ISO8601DateFormatter()
        let now = Date()
        let recent: [[String: Any]] = rows.prefix(8).map { row in
            [
                "message_id": row.message_ids?.first ?? row.id,
                "thread_id": row.thread_id,
                "subject": row.subject,
                "snippet": row.snippet,
                "from_name": row.sender,
                "from_email": email,
                "date": iso.string(from: row.date),
                "direction": "inbound",
                "has_attachments": row.has_attachments
            ]
        }
        var payload: [String: Any] = [
            "account_id": "sample",
            "email": email,
            "first_seen_at": iso.string(from: now.addingTimeInterval(-86_400 * 210)),
            "last_seen_at": iso.string(from: rows.first?.date ?? now.addingTimeInterval(-3_600)),
            "last_inbound_at": iso.string(from: rows.first?.date ?? now.addingTimeInterval(-3_600)),
            "total_inbound": max(rows.count, 1) * 6,
            "total_outbound": 0,
            "replied_count": 0,
            "cadence_days_p50": 7.0,
            "is_list_sender": true,
            "open_thread_count": 0,
            "inbound_storage_bytes": 2_400_000,
            "attachment_count": 0,
            "recent_messages": recent
        ]
        if let name { payload["display_name"] = name }
        guard let data = try? JSONSerialization.data(withJSONObject: payload) else { return nil }
        return try? MxrJSON.makeDecoder().decode(MxrSenderProfile.self, from: data)
    }

    public static func subscriptions() -> [MxrSubscription] {
        let now = Date()
        return [
            MxrSubscription(
                account_id: "sample",
                sender_name: "Platformer",
                sender_email: "news@platformer.news",
                message_count: 42,
                opened_count: 31,
                archived_unread_count: 2,
                latest_message_id: "sample-sub-1",
                latest_thread_id: "sample-sub-1",
                latest_subject: "The week in platforms",
                latest_snippet: "Three stories worth your time this week.",
                latest_date: now.addingTimeInterval(-7_200),
                unread: true
            ),
            MxrSubscription(
                account_id: "sample",
                sender_name: "Shop Weekly",
                sender_email: "deals@shopweekly.example",
                message_count: 118,
                opened_count: 4,
                archived_unread_count: 96,
                latest_message_id: "sample-sub-2",
                latest_thread_id: "sample-sub-2",
                latest_subject: "Up to 40% off this weekend",
                latest_snippet: "Our biggest sale of the season starts now.",
                latest_date: now.addingTimeInterval(-86_400)
            ),
            MxrSubscription(
                account_id: "sample",
                sender_name: "Status Alerts",
                sender_email: "noreply@status.example",
                message_count: 9,
                opened_count: 9,
                archived_unread_count: 0,
                latest_message_id: "sample-sub-3",
                latest_thread_id: "sample-sub-3",
                latest_subject: "Scheduled maintenance complete",
                latest_snippet: "All systems are running normally.",
                latest_date: now.addingTimeInterval(-86_400 * 3)
            )
        ]
    }
}
