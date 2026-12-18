import Foundation

extension SampleMailboxProvider {
    public static func desk() -> MxrDeskData {
        let now = Date()
        let owed = nowData().people.rows.map(\.row)
        let waiting = [
            MxrDeskRow(
                lane: "waiting",
                account_id: workAccountID,
                thread_id: "thr-iris-tokens",
                message_id: "msg-iris-2",
                message_ids: ["msg-iris-1", "msg-iris-2"],
                counterparty_email: "iris@security.example",
                counterparty_name: "Iris Security",
                subject: "Rotating the deploy tokens",
                reason: "you asked a question",
                since: now.addingTimeInterval(-3 * 86_400),
                age_seconds: 3 * 86_400,
                usual_seconds: 86_400,
                usual_samples: 6,
                overdue: true,
                unread: false
            ),
            MxrDeskRow(
                lane: "waiting",
                account_id: personalAccountID,
                thread_id: "thr-maya-visit",
                message_id: "msg-maya-2",
                message_ids: ["msg-maya-1", "msg-maya-2"],
                counterparty_email: "maya@family.example",
                counterparty_name: "Maya",
                subject: "Visit in March",
                reason: "you suggested dates",
                since: now.addingTimeInterval(-5 * 3600),
                age_seconds: 5 * 3600,
                unread: false
            )
        ]
        return MxrDeskData(
            owed: MxrDeskLane(rows: owed),
            waiting: MxrDeskLane(rows: waiting),
            people: MxrPeopleSplit(write_with: UInt32(owed.count), others: 1),
            generated_at: now
        )
    }

    public static func replyQueue() -> [MxrReplyQueueMessage] {
        [
            MxrReplyQueueMessage(
                id: "msg-lease-1",
                thread_id: "thr-lease-1",
                account_id: personalAccountID,
                subject: "Lease renewal questions",
                snippet: "Could you let me know by the end of the month?",
                date: Date().addingTimeInterval(-2 * 86_400),
                from: MxrReplyQueueSender(name: "Harbor Lettings", email: "lettings@harbor.example")
            )
        ]
    }

    public static func deliveries(filter: String) -> [MxrDelivery] {
        let now = Date()
        let calendar = Calendar.current
        let tomorrow = calendar.date(byAdding: .day, value: 1, to: calendar.startOfDay(for: now)) ?? now
        let all = [
            MxrDelivery(
                id: "9f1c2b9e-1111-4c1a-9a51-000000000001",
                account_id: personalAccountID,
                merchant: "Field Notes Supply",
                carrier: "dhl",
                tracking_number: "JD014600006281",
                tracking_url: "https://www.dhl.com/en/express/tracking.html?AWB=JD014600006281",
                order_number: "FN-20419",
                status: "out_for_delivery",
                eta_from: calendar.date(bySettingHour: 9, minute: 0, second: 0, of: now),
                eta_until: calendar.date(bySettingHour: 13, minute: 0, second: 0, of: now),
                items: [MxrDeliveryItem(name: "Pocket notebooks", quantity: 3)],
                thread_id: "thr-upd-1",
                last_event_at: now.addingTimeInterval(-3600)
            ),
            MxrDelivery(
                id: "9f1c2b9e-1111-4c1a-9a51-000000000002",
                account_id: workAccountID,
                merchant: nil,
                carrier: "ups",
                tracking_number: "1Z999AA10123456784",
                tracking_url: "https://www.ups.com/track?tracknum=1Z999AA10123456784",
                status: "in_transit",
                eta_from: tomorrow,
                eta_until: calendar.date(bySettingHour: 23, minute: 59, second: 0, of: tomorrow),
                items: [MxrDeliveryItem(name: "USB-C dock")],
                thread_id: "thr-upd-2",
                last_event_at: now.addingTimeInterval(-7200)
            ),
            MxrDelivery(
                id: "9f1c2b9e-1111-4c1a-9a51-000000000003",
                account_id: personalAccountID,
                merchant: "Book Depot",
                carrier: "royal_mail",
                status: "delivered",
                delivered_at: now.addingTimeInterval(-2 * 86_400),
                items: [MxrDeliveryItem(name: "Designing Data-Intensive Applications")],
                last_event_at: now.addingTimeInterval(-2 * 86_400)
            )
        ]
        switch filter {
        case "active": return all.filter { $0.delivered_at == nil }
        case "delivered": return all.filter { $0.delivered_at != nil }
        default: return all
        }
    }

    public static func commitments(status: String) -> [MxrCommitment] {
        let now = Date()
        let all = [
            MxrCommitment(
                id: "cmt-sample-1",
                account_id: workAccountID,
                email: "pat@studio.example",
                thread_id: "thr-pat-rustconf",
                direction: "yours",
                status: "open",
                who_owes: "You",
                what: "Confirm the RustConf talk slot",
                by_when: now.addingTimeInterval(2 * 86_400),
                evidence_msg_id: "msg-pat-2",
                extracted_at: now.addingTimeInterval(-7200)
            ),
            MxrCommitment(
                id: "cmt-sample-2",
                account_id: workAccountID,
                email: "wendy@platform.example",
                thread_id: "thr-wendy-api",
                direction: "yours",
                status: "open",
                who_owes: "You",
                what: "Send feedback on cursor replay",
                by_when: now.addingTimeInterval(-86_400),
                evidence_msg_id: "msg-wendy-1",
                extracted_at: now.addingTimeInterval(-3 * 86_400)
            ),
            MxrCommitment(
                id: "cmt-sample-3",
                account_id: workAccountID,
                email: "iris@security.example",
                thread_id: "thr-iris-tokens",
                direction: "theirs",
                status: "open",
                who_owes: "Iris Security",
                what: "Share the new token rotation runbook",
                by_when: nil,
                evidence_msg_id: "msg-iris-1",
                extracted_at: now.addingTimeInterval(-4 * 86_400)
            ),
            MxrCommitment(
                id: "cmt-sample-4",
                account_id: personalAccountID,
                email: "maya@family.example",
                thread_id: "thr-maya-visit",
                direction: "yours",
                status: "resolved",
                who_owes: "You",
                what: "Book the train tickets",
                by_when: now.addingTimeInterval(-6 * 86_400),
                evidence_msg_id: "msg-maya-1",
                extracted_at: now.addingTimeInterval(-9 * 86_400)
            )
        ]
        return all.filter { $0.status == status }
    }

    public static func activity() -> [MxrActivityEntry] {
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        return [
            MxrActivityEntry(id: 6, ts: now - 120_000, account_id: workAccountID, source: "web", action: "mail.archive", target_kind: "thread", target_id: "thr-upd-1", tier: "standard", context: .object(["count": .number(3), "mutation_id": .string("sample-archive")]), mutation_id: "sample-archive"),
            MxrActivityEntry(id: 5, ts: now - 900_000, account_id: workAccountID, source: "cli", action: "mail.snooze", target_kind: "message", target_id: "msg-wendy-1", tier: "standard"),
            MxrActivityEntry(id: 4, ts: now - 3_600_000, account_id: personalAccountID, source: "tui", action: "mail.reply", target_kind: "message", target_id: "msg-maya-2", tier: "important"),
            MxrActivityEntry(id: 3, ts: now - 7_200_000, source: "daemon", action: "account.sync", tier: "ephemeral"),
            MxrActivityEntry(id: 2, ts: now - 18_000_000, account_id: workAccountID, source: "web", action: "mail.label", target_kind: "message", target_id: "msg-inv-1", tier: "standard", context: .object(["label": .string("Finance")])),
            MxrActivityEntry(id: 1, ts: now - 40_000_000, source: "daemon", action: "app.start", tier: "standard")
        ]
    }

    public static func storageBreakdown(groupBy: String) -> [MxrStorageBucket] {
        switch groupBy {
        case "mimetype":
            return [
                MxrStorageBucket(key: "application/pdf", bytes: 412_000_000, count: 820),
                MxrStorageBucket(key: "image/jpeg", bytes: 301_000_000, count: 2_410),
                MxrStorageBucket(key: "text/html", bytes: 96_000_000, count: 18_300),
                MxrStorageBucket(key: "image/png", bytes: 61_000_000, count: 1_120)
            ]
        case "label":
            return [
                MxrStorageBucket(key: "Inbox", bytes: 520_000_000, count: 9_800),
                MxrStorageBucket(key: "Finance", bytes: 140_000_000, count: 640),
                MxrStorageBucket(key: "Travel", bytes: 88_000_000, count: 210)
            ]
        default:
            return [
                MxrStorageBucket(key: "photos@family.example", bytes: 288_000_000, count: 310),
                MxrStorageBucket(key: "billing@vendor.example", bytes: 120_000_000, count: 96),
                MxrStorageBucket(key: "editors@changelog.example", bytes: 74_000_000, count: 420),
                MxrStorageBucket(key: "pat@studio.example", bytes: 41_000_000, count: 230),
                MxrStorageBucket(key: "noreply@github.com", bytes: 22_000_000, count: 3_100)
            ]
        }
    }

    public static func largestMessages() -> [MxrLargestMessage] {
        let now = Date()
        return [
            MxrLargestMessage(message_id: "msg-big-1", from_email: "photos@family.example", subject: "Holiday photos", size_bytes: 24_800_000, date: now.addingTimeInterval(-12 * 86_400)),
            MxrLargestMessage(message_id: "msg-big-2", from_email: "billing@vendor.example", subject: "Invoice 2847 with attachments", size_bytes: 9_400_000, date: now.addingTimeInterval(-3 * 86_400))
        ]
    }

    public static func staleThreads(perspective: String) -> [MxrStaleThread] {
        let now = Date()
        if perspective == "theirs" {
            return [
                MxrStaleThread(thread_id: "thr-iris-tokens", latest_message_id: "msg-iris-2", latest_subject: "Rotating the deploy tokens", counterparty_email: "iris@security.example", latest_date: now.addingTimeInterval(-18 * 86_400), days_stale: 18)
            ]
        }
        return [
            MxrStaleThread(thread_id: "thr-lease-1", latest_message_id: "msg-lease-1", latest_subject: "Lease renewal questions", counterparty_email: "lettings@harbor.example", latest_date: now.addingTimeInterval(-21 * 86_400), days_stale: 21)
        ]
    }

    public static func contactAsymmetry() -> [MxrContactAsymmetry] {
        [
            MxrContactAsymmetry(email: "recruiter@hiring.example", display_name: "Sam Recruiter", total_inbound: 24, total_outbound: 1, asymmetry: 0.92),
            MxrContactAsymmetry(email: "maya@family.example", display_name: "Maya", total_inbound: 4, total_outbound: 19, asymmetry: -0.65)
        ]
    }

    public static func contactDecay() -> [MxrContactDecay] {
        [
            MxrContactDecay(email: "old.friend@mail.example", display_name: "Jo", last_inbound_at: Date().addingTimeInterval(-64 * 86_400), days_since_inbound: 64)
        ]
    }

    public static func responseTime(direction: String) -> MxrResponseTimeSummary {
        let mine = direction == "i_replied"
        return MxrResponseTimeSummary(
            sample_count: mine ? 182 : 240,
            clock_p50_seconds: mine ? 5_400 : 9_000,
            clock_p90_seconds: mine ? 86_400 : 172_800,
            business_hours_p50_seconds: mine ? 3_600 : 7_200,
            business_hours_p90_seconds: mine ? 28_800 : 57_600,
            histogram: [
                MxrResponseTimeBucket(upper_bound_seconds: 3_600, count: mine ? 70 : 60),
                MxrResponseTimeBucket(upper_bound_seconds: 14_400, count: mine ? 50 : 70),
                MxrResponseTimeBucket(upper_bound_seconds: 86_400, count: mine ? 44 : 72),
                MxrResponseTimeBucket(upper_bound_seconds: 604_800, count: mine ? 14 : 30),
                MxrResponseTimeBucket(upper_bound_seconds: 4_294_967_295, count: mine ? 4 : 8)
            ]
        )
    }

    public static func wrapped(since: Date, until: Date) -> MxrWrappedSummary? {
        let iso = ISO8601DateFormatter()
        let busiest = iso.string(from: until.addingTimeInterval(-9 * 86_400))
        let json = """
        {
          "label": "wrapped",
          "window_start": "\(iso.string(from: since))",
          "window_end": "\(iso.string(from: until))",
          "volume": {"inbound_count": 4210, "outbound_count": 612, "thread_count": 2980},
          "time_patterns": {
            "busiest_day_of_week": "Tuesday", "busiest_day_of_week_count": 902,
            "busiest_hour_utc": 9, "busiest_hour_count": 410,
            "busiest_date": "\(busiest)", "busiest_date_count": 121,
            "day_of_week_distribution": [780, 902, 840, 760, 690, 420, 430]
          },
          "top_contacts": {
            "most_emailed_to_me": [
              {"email": "pat@studio.example", "display_name": "Pat Colleague", "count": 88},
              {"email": "wendy@platform.example", "display_name": "Wendy Data", "count": 61}
            ],
            "most_emailed_by_me": [], "most_asymmetric": []
          },
          "reply_discipline": {
            "sample_count": 182, "clock_p50_seconds": 5400, "clock_p90_seconds": 86400,
            "fastest": {"counterparty_email": "pat@studio.example", "latency_seconds": 95, "replied_at": "\(busiest)"}
          },
          "storage": {"total_bytes": 1840000000, "top_mimetype": {"key": "application/pdf", "bytes": 412000000, "count": 820}},
          "newsletters": {"unique_lists": 37, "list_share_of_inbound_pct": 41.5},
          "superlatives": {
            "longest_thread": {"thread_id": "thr-wendy-api", "subject": "API design discussion for sync cursors", "message_count": 42},
            "most_ghosted": {"email": "recruiter@agency.example", "inbound_count": 14, "outbound_count": 0}
          }
        }
        """
        return try? MxrJSON.makeDecoder().decode(MxrWrappedSummary.self, from: Data(json.utf8))
    }

    public static func cadenceDrift() -> [MxrCadenceDriftRow] {
        [
            MxrCadenceDriftRow(email: "maya@family.example", display_name: "Maya", expected_days: 7, drift_days: 5.5, last_contact_at: Date().addingTimeInterval(-12.5 * 86_400))
        ]
    }

    public static func cadenceWatchlist() -> [MxrCadenceWatchEntry] {
        [
            MxrCadenceWatchEntry(account_id: personalAccountID, email: "maya@family.example", expected_days: 7, note: nil, added_at: Date().addingTimeInterval(-40 * 86_400))
        ]
    }

    public static func senderSubscriptions() -> [MxrSenderSubscription] {
        let now = Date()
        return [
            MxrSenderSubscription(account_id: personalAccountID, sender_email: "deals@shop.example", sender_name: "Shop Deals", message_count: 140, opened_count: 3, latest_message_id: "msg-sub-1", latest_subject: "48 hours only", latest_date: now.addingTimeInterval(-3600)),
            MxrSenderSubscription(account_id: personalAccountID, sender_email: "editors@changelog.example", sender_name: "The Changelog", message_count: 52, opened_count: 44, latest_message_id: "msg-read-1", latest_subject: "The state of Rust in 2026", latest_date: now.addingTimeInterval(-28_800))
        ]
    }

    public static func searchGroups() -> MxrSearchGroups {
        MxrSearchGroups(
            total: 57,
            groups: [
                MxrSearchGroup(key: "noreply@github.com", label: "GitHub", count: 31, unread: 31),
                MxrSearchGroup(key: "deals@shop.example", label: "Shop Deals", count: 14, unread: 14),
                MxrSearchGroup(key: "pat@studio.example", label: "Pat Colleague", count: 12, unread: 4)
            ]
        )
    }
}
