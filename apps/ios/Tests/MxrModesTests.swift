import Foundation
import Testing
@testable import Mxr

struct MxrModesDecodingTests {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try MxrJSON.makeDecoder().decode(type, from: Data(json.utf8))
    }

    @Test func deskDecodesLanesAndToleratesMissingOnes() throws {
        let desk = try decode(MxrDeskData.self, """
        {
          "kind": "desk",
          "account_id": null,
          "owed": {
            "rows": [{
              "lane": "owed", "account_id": "acc-1", "thread_id": "t-1", "message_id": "m-1",
              "message_ids": ["m-1"], "counterparty_email": "pat@example.com", "counterparty_name": "Pat",
              "subject": "Budget", "reason": "they asked a question", "since": "2026-12-10T09:00:00Z",
              "age_seconds": 172800, "usual_seconds": 3600, "usual_samples": 4, "overdue": true,
              "unread": false, "starred": false, "commitment_id": null, "back_at": null
            }],
            "total": 3
          },
          "waiting": {"rows": [], "total": 0},
          "people": {"write_with": 2, "others": 5},
          "generated_at": "2026-12-12T09:00:00.123Z"
        }
        """)
        #expect(desk.owed.rows.count == 1)
        #expect(desk.owed.total == 3)
        #expect(desk.owed.rows.first?.usual_seconds == 3600)
        #expect(desk.due.rows.isEmpty)
        #expect(desk.people_new.total == 0)
        #expect(desk.people.others == 5)
    }

    @Test func deskDoneResultCarriesMutationID() throws {
        let result = try decode(MxrDeskDoneResult.self, """
        {"kind": "desk_items_resolved", "items": [], "dry_run": false, "mutation_id": "mut-9"}
        """)
        #expect(result.mutation_id == "mut-9")
        #expect(result.dry_run == false)
    }

    @Test func deliveriesDecodeAndOnlyKeepWebTrackingLinks() throws {
        let envelope = try decode(MxrDeliveriesEnvelope.self, """
        {"deliveries": [
          {"id": "d-1", "account_id": "acc-1", "merchant": "Shop", "carrier": "royal_mail",
           "tracking_number": "RM1", "tracking_url": "https://track.example/RM1", "order_number": "42",
           "status": "in_transit", "eta_from": "2026-12-18", "eta_until": "2026-12-19",
           "delivered_at": null, "items": [{"name": "Lamp", "quantity": 1}], "thread_id": "t-1",
           "last_event_at": "2026-12-16T10:00:00Z"},
          {"id": "d-2", "account_id": "acc-1", "status": "delivered", "tracking_url": "javascript:alert(1)"}
        ]}
        """)
        #expect(envelope.deliveries.count == 2)
        #expect(envelope.deliveries[0].trackingLink?.host == "track.example")
        #expect(envelope.deliveries[0].items.first?.name == "Lamp")
        #expect(envelope.deliveries[1].trackingLink == nil)
        #expect(envelope.deliveries[1].items.isEmpty)
    }

    @Test func commitmentsDecodeDirection() throws {
        let list = try decode(MxrCommitmentList.self, """
        {"kind": "commitment_list", "commitments": [
          {"id": "c-1", "account_id": "acc-1", "email": "pat@example.com", "thread_id": "t-1",
           "direction": "outbound", "status": "open", "who_owes": "me", "what": "Send the deck",
           "by_when": "2026-12-20T17:00:00Z", "date_unverified": false, "evidence_msg_id": "m-1",
           "extracted_at": "2026-12-15T08:00:00Z"}
        ]}
        """)
        #expect(list.commitments.count == 1)
        #expect(list.commitments[0].by_when != nil)
    }

    @Test func activityPageDecodesLooseContextAndCursor() throws {
        let page = try decode(MxrActivityPage.self, """
        {"kind": "activity_entries", "entries": [
          {"id": 7, "ts": 1765900000000, "account_id": null, "source": "web", "action": "mail.archive",
           "target_kind": "thread", "target_id": "t-1", "tier": "standard",
           "context": {"count": 2, "query": "invoice"}, "redacted": false}
        ], "next_cursor": {"ts": 1765890000000, "id": 6}}
        """)
        #expect(page.entries.first?.context?.plainText == "count: 2, query: invoice")
        #expect(page.next_cursor?.queryValue == "1765890000000,6")
        #expect(page.entries.first?.date == Date(timeIntervalSince1970: 1_765_900_000))
    }

    @Test func responseTimeAndSearchGroupsDecode() throws {
        struct ResponseEnvelope: Decodable { let summary: MxrResponseTimeSummary }
        let response = try decode(ResponseEnvelope.self, """
        {"kind": "response_time", "summary": {"sample_count": 3, "clock_p50_seconds": 3600,
         "clock_p90_seconds": 7200, "business_hours_p50_seconds": null,
         "histogram": [{"upper_bound_seconds": 3600, "count": 2}, {"upper_bound_seconds": 4294967295, "count": 1}]}}
        """)
        #expect(response.summary.histogram.count == 2)
        #expect(response.summary.business_hours_p90_seconds == nil)

        let groups = try decode(MxrSearchGroups.self, """
        {"query": "is:unread", "group_by": "from", "total": 12,
         "groups": [{"key": "pat@example.com", "label": "Pat", "count": 9, "unread": 9}]}
        """)
        #expect(groups.total == 12)
        #expect(groups.groups.first?.label == "Pat")
    }

    @Test func wrappedSummaryDecodesServerShape() throws {
        struct Envelope: Decodable { let summary: MxrWrappedSummary }
        let wrapped = try decode(Envelope.self, """
        {"kind": "wrapped", "summary": {
          "label": "wrapped", "window_start": "2026-09-17T00:00:00Z", "window_end": "2026-12-16T00:00:00Z",
          "volume": {"inbound_count": 10, "outbound_count": 4, "thread_count": 8},
          "time_patterns": {"busiest_day_of_week": "Tuesday", "busiest_day_of_week_count": 5,
            "busiest_hour_utc": 9, "busiest_hour_count": 3, "busiest_date": "2026-11-03",
            "busiest_date_count": 4, "day_of_week_distribution": [1, 5, 2, 2, 2, 1, 1]},
          "top_contacts": {"most_emailed_to_me": [{"email": "pat@example.com", "display_name": null, "count": 6}],
            "most_emailed_by_me": [], "most_asymmetric": []},
          "reply_discipline": {"sample_count": 3, "clock_p50_seconds": 600, "clock_p90_seconds": 9000,
            "business_hours_p50_seconds": null, "business_hours_p90_seconds": null,
            "fastest": {"counterparty_email": "pat@example.com", "latency_seconds": 60, "replied_at": "2026-11-03T09:01:00Z"},
            "slowest": null},
          "storage": {"total_bytes": 2048, "top_mimetype": {"key": "application/pdf", "bytes": 1024, "count": 1},
            "heaviest_message": {"message_id": "m-1", "from_email": "pat@example.com", "subject": "Scan",
              "size_bytes": 1024, "date": "2026-11-03T09:00:00Z"}},
          "newsletters": {"unique_lists": 2, "top_list": null, "list_share_of_inbound_pct": 20.0},
          "superlatives": {"longest_thread": null, "most_ghosted": {"email": "x@example.com", "inbound_count": 3, "outbound_count": 0}}
        }}
        """)
        #expect(wrapped.summary.totalMessages == 14)
        #expect(wrapped.summary.reply_discipline?.fastest?.latency_seconds == 60)
        #expect(wrapped.summary.storage.heaviest_message?.message_id == "m-1")
        #expect(wrapped.summary.superlatives.most_ghosted?.inbound_count == 3)
        #expect(WrappedText.tiles(wrapped.summary).first?.value == 14.formatted())
    }

    @Test func sampleDataDecodesForEveryScreen() {
        let now = Date.now
        #expect(SampleMailboxProvider.wrapped(since: now.addingTimeInterval(-90 * 86_400), until: now) != nil)
        #expect(!SampleMailboxProvider.desk().owed.rows.isEmpty)
        #expect(!SampleMailboxProvider.deliveries(filter: "all").isEmpty)
        #expect(!SampleMailboxProvider.commitments(status: "open").isEmpty)
        #expect(!SampleMailboxProvider.activity().isEmpty)
        #expect(!SampleMailboxProvider.senderSubscriptions().isEmpty)
    }
}

struct MxrModesTextTests {
    @Test func deliveryTextMatchesWebWording() {
        #expect(DeliveryText.status("out_for_delivery") == "Out for delivery")
        #expect(DeliveryText.status("held_at_customs") == "Held at customs")
        #expect(DeliveryText.tone("exception") == .attention)
        #expect(DeliveryText.tone("delivered") == .done)
        #expect(DeliveryText.tone("in_transit") == .normal)
        #expect(DeliveryText.carrier("royal_mail") == "Royal Mail")
        #expect(DeliveryText.carrier("dhl") == "DHL")
        #expect(DeliveryText.carrier("fedex") == "FedEx")
    }

    @Test func activityWordsFallBackToPlainText() {
        #expect(ActivityText.describe("mail.archive") == "Archived")
        #expect(ActivityText.describe("rules.dry_run") == "Rules dry run")
    }

    @Test func activityPauseMarkerHonoursUntil() {
        let now = Date(timeIntervalSince1970: 1_000)
        let open = MxrActivityEntry(id: 1, ts: 0, source: "web", action: "activity.paused")
        let expired = MxrActivityEntry(id: 2, ts: 0, source: "web", action: "activity.paused", context: .object(["until": .number(500_000)]))
        let resumed = MxrActivityEntry(id: 3, ts: 0, source: "web", action: "activity.resumed")
        #expect(ActivityText.isPaused(open, now: now))
        #expect(!ActivityText.isPaused(expired, now: now))
        #expect(!ActivityText.isPaused(resumed, now: now))
        #expect(!ActivityText.isPaused(nil, now: now))
    }

    @Test func responseBucketsReadAsRanges() {
        #expect(AnalyticsText.bucketLabel(upper: 3600, previous: nil) == "under 1h")
        #expect(AnalyticsText.bucketLabel(upper: AnalyticsText.openEnded, previous: 86_400) == "1d or more")
    }

    @Test func searchGroupDrillQuotesSpacedKeys() {
        #expect(SearchGroupsDashboardView.drillQuery("is:unread", groupBy: .from, key: "pat@example.com") == "is:unread from:pat@example.com")
        #expect(SearchGroupsDashboardView.drillQuery("is:unread", groupBy: .category, key: "Big News") == "is:unread category:\"Big News\"")
    }

    @Test func subscriptionsSortLeastOpenedFirst() {
        let date = Date(timeIntervalSince1970: 0)
        let rows = [
            MxrSenderSubscription(account_id: "a", sender_email: "read@x", sender_name: nil, message_count: 10, opened_count: 9, latest_message_id: "1", latest_subject: "", latest_date: date),
            MxrSenderSubscription(account_id: "a", sender_email: "ignored@x", sender_name: nil, message_count: 4, opened_count: 0, latest_message_id: "2", latest_subject: "", latest_date: date.addingTimeInterval(10))
        ]
        #expect(SubscriptionsDashboardView.sorted(rows, by: .lowOpen).first?.sender_email == "ignored@x")
        #expect(SubscriptionsDashboardView.sorted(rows, by: .volume).first?.sender_email == "read@x")
        #expect(SubscriptionsDashboardView.sorted(rows, by: .recent).first?.sender_email == "ignored@x")
    }

    @Test func subscriptionsDashboardLeavesUnknownOpenRatesLast() {
        let date = Date(timeIntervalSince1970: 0)
        let rows = [
            MxrSenderSubscription(account_id: "a", sender_email: "unknown@x", sender_name: nil, message_count: 90, opened_count: nil, latest_message_id: "1", latest_subject: "", latest_date: date),
            MxrSenderSubscription(account_id: "a", sender_email: "quiet@x", sender_name: nil, message_count: 4, opened_count: 0, archived_unread_count: 1, latest_message_id: "2", latest_subject: "", latest_date: date),
            MxrSenderSubscription(account_id: "a", sender_email: "buried@x", sender_name: nil, message_count: 4, opened_count: 0, archived_unread_count: 4, latest_message_id: "3", latest_subject: "", latest_date: date)
        ]
        #expect(SubscriptionsDashboardView.sorted(rows, by: .lowOpen).map(\.sender_email) == ["buried@x", "quiet@x", "unknown@x"])
        #expect(SubscriptionsDashboardView.openedText(rows[0]) == nil)
        #expect(SubscriptionsDashboardView.openedText(rows[1]) == "0% opened")
    }

    @Test func modeCountsReadPlainly() {
        #expect(ModeCount.plural(1, "entry", "entries") == "1 entry")
        #expect(ModeCount.plural(3, "entry", "entries") == "3 entries")
        #expect(ModeCount.duration(90) == "2m")
        #expect(ModeCount.duration(5400) == "1.5h")
        #expect(ModeCount.duration(nil) == "n/a")
        #expect(ModeCount.shortDuration(172_800) == "2d")
    }

    @Test func hostOnlyErrorsAreNamed() {
        let hostOnly = ModeLoadError(
            MxrAPIError.serverError(status: 403, code: nil, message: "ListActivity runs only on the host"),
            isOffline: false
        )
        #expect(hostOnly.kind == .hostOnly)
        #expect(!hostOnly.canRetry)
        let grant = ModeLoadError(
            MxrAPIError.serverError(status: 403, code: nil, message: "needs a host-approved grant"),
            isOffline: false
        )
        #expect(grant.kind == .needsGrant)
        #expect(grant.canRetry)
        #expect(grant.title(for: "Activity") == "This phone does not have permission.")
        #expect(ModeLoadError(MxrAPIError.unreachable("down"), isOffline: false).kind == .offline)
    }

    @Test func permissionErrorsKeepTheCapabilityAndCommand() {
        let permission = MxrPermissionRequired(
            capability: "mail_triage",
            grantCommand: "mxr serve clients grant phone-1 --allow-triage --confirm",
            message: "Remote operation `RedactActivity` needs a host-approved grant this connection lacks"
        )
        let error = ModeLoadError(MxrAPIError.permissionRequired(permission), isOffline: false)
        #expect(error.kind == .needsGrant)
        #expect(error.permission == permission)
        #expect(error.stillWorks == "Grant Triage on your computer, then check again.")

        let legacy = ModeLoadError(
            MxrAPIError.serverError(
                status: 403,
                code: nil,
                message: "Remote operation `ManageClients` needs a host-approved grant this connection lacks; only the host can grant it: run mxr serve clients grant phone-1 --allow-admin --confirm on the host"
            ),
            isOffline: false
        )
        #expect(legacy.kind == .needsGrant)
        #expect(legacy.permission?.capability == "remote_admin")
        #expect(legacy.permission?.grantCommand == "mxr serve clients grant phone-1 --allow-admin --confirm")

        let hostOnly = ModeLoadError(
            MxrAPIError.serverError(status: 403, code: "remote_authority_denied", message: "ExportActivity runs only on the host"),
            isOffline: false
        )
        #expect(hostOnly.kind == .hostOnly)
        #expect(hostOnly.permission == nil)
    }
}

struct MxrFocusSessionTests {
    private func item(_ id: String) -> FocusItem {
        FocusItem(threadID: id, messageID: "m-\(id)", accountID: nil, sender: id, subject: id, reason: "", source: .owed)
    }

    @Test func skipRotatesAndLastSkipDefers() {
        var session = FocusSession()
        session.sync([item("a"), item("b")])
        #expect(session.current?.threadID == "a")
        session.skip()
        #expect(session.current?.threadID == "b")
        session.markHandled("b")
        session.skip()
        #expect(session.current == nil)
        #expect(session.deferred == ["a"])
        session.revisit()
        #expect(session.current?.threadID == "a")
    }

    @Test func syncKeepsCurrentAndAppendsArrivals() {
        var session = FocusSession()
        session.sync([item("a"), item("b")])
        session.sync([item("b"), item("c")])
        #expect(session.queue == ["a", "b", "c"])
        session.markHandled("a")
        #expect(session.done == 1)
        #expect(session.position == 2)
        session.restore("a")
        #expect(session.current?.threadID == "a")
        #expect(session.done == 0)
    }

    @Test func promiseDueLabelsFlagOverdue() {
        let now = Date(timeIntervalSince1970: 1_766_000_000)
        let json = """
        {"id": "c", "account_id": "a", "thread_id": "t", "direction": "outbound", "status": "open",
         "what": "Send it", "by_when": "2025-12-01T00:00:00Z", "evidence_msg_id": "m", "extracted_at": "2025-11-01T00:00:00Z"}
        """
        let commitment = try? MxrJSON.makeDecoder().decode(MxrCommitment.self, from: Data(json.utf8))
        guard let commitment else {
            Issue.record("commitment did not decode")
            return
        }
        #expect(PromiseText.due(commitment, now: now).tone == .danger)
    }
}
