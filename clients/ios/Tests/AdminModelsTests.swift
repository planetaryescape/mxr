import Foundation
import Testing
@testable import Mxr

struct AdminModelsTests {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try MxrJSON.makeDecoder().decode(type, from: Data(json.utf8))
    }

    @Test func decodesJobsAndBuildsTheProgressLine() throws {
        let json = """
        {"kind":"Jobs","jobs":[
          {"job_id":"j1","kind":"archive_selection","status":"running",
           "progress":{"total":200,"completed":50,"succeeded":45,"skipped":3,"failed":2},
           "undo_ids":[],"started_at":1765960000000,"undo_id_count":4},
          {"job_id":"j2","kind":"mark_read","status":"failed",
           "progress":{"total":0,"completed":0,"succeeded":0,"skipped":0,"failed":0},
           "error":"Provider refused","started_at":1765960000000}
        ]}
        """
        let env = try decode(MxrJobsEnvelope.self, json)
        #expect(env.jobs.count == 2)
        let running = env.jobs[0]
        #expect(running.isActive)
        #expect(running.title == "archive selection")
        #expect(running.fraction == 0.25)
        let now = running.startedDate.addingTimeInterval(7200)
        #expect(running.progressLine(now: now) == "50 of 200 messages (25%) · 45 done · 3 skipped · 2 failed · started 2h ago · 4 undo ids")
        #expect(running.startedDate == Date(timeIntervalSince1970: 1_765_960_000))
        let failed = env.jobs[1]
        #expect(!failed.isActive)
        #expect(failed.statusLabel == "Failed")
        #expect(failed.error == "Provider refused")
        #expect(failed.fraction == 0)
    }

    @Test func decodesFullAdminStatusWithTaggedFeatureHealth() throws {
        let json = """
        {"workspace_owner_supported":true,"recovery_supported":true,"recovery":null,
         "uptime_secs":7500,"accounts":["a"],"total_messages":1234,"daemon_pid":99,
         "sync_statuses":[{"account_id":"a","account_name":"Work","last_attempt_at":null,
           "last_success_at":"2026-12-17T10:00:00Z","last_error":null,"failure_class":null,
           "consecutive_failures":2,"backoff_until":null,"sync_in_progress":false,
           "current_cursor_summary":null,"last_synced_count":5,"healthy":false}],
         "protocol_version":38,"daemon_version":"0.9.1","daemon_build_id":null,
         "repair_required":false,"semantic_runtime":null,
         "feature_health":{"search":{"status":"healthy"},"semantic":{"status":"degraded","reason":"Index is rebuilding"},
           "summarize":{"status":"disabled"},"relationship_profile":{"status":"healthy"},"commitments":{"status":"healthy"},
           "draft_assist":{"status":"healthy"},"voice_match":{"status":"healthy"},"humanizer":{"status":"healthy"}},
         "degraded":true,"instance":"default","is_demo":false}
        """
        let status = try decode(MxrAdminStatusFull.self, json)
        #expect(status.recovery_supported)
        #expect(status.total_messages == 1234)
        #expect(status.daemon_pid == 99)
        #expect(status.healthLabel == "Degraded")
        #expect(MxrAdminStatusFull.uptimeText(status.uptime_secs) == "2h 5m")
        #expect(MxrAdminStatusFull.uptimeText(90_000) == "1d 1h")
        let entries = status.feature_health?.entries ?? []
        #expect(entries.count == 8)
        #expect(entries.first?.key == "search")
        #expect(entries[1].health == .degraded(reason: "Index is rebuilding"))
        #expect(entries[1].health.reason == "Index is rebuilding")
        #expect(entries[2].health.label == "Off")
        let sync = try #require(status.sync_statuses.first)
        #expect(sync.stateLabel == "Failing")
        let now = try #require(MxrJSON.parseDate("2026-12-17T13:00:00Z"))
        #expect(sync.detailLine(now: now) == "last synced 3h ago · 2 failures in a row")
    }

    @Test func decodesDoctorReportLeniently() throws {
        let json = """
        {"report":{"healthy":false,"health_class":"repair_required","lexical_index_freshness":"stale",
          "data_dir_exists":true,"database_exists":true,"index_exists":false,"socket_exists":true,
          "socket_reachable":true,"stale_socket":false,"daemon_running":true,"daemon_pid":1,
          "index_lock_held":false,"index_lock_error":null,"database_path":"/x/db","database_size_bytes":2048,
          "index_path":"/x/idx","index_size_bytes":0,"log_path":"/x/log","log_size_bytes":10,
          "sync_statuses":[],"recent_sync_events":[],"recent_error_logs":[],
          "recommended_next_steps":["mxr doctor --reindex"],
          "findings":[{"category":"search_index","severity":"error","message":"Index missing","remediation":["mxr doctor --reindex"]},
                      {"category":"o_auth","severity":"warning","message":"Token expires soon"}],
          "data_stats":{"accounts":1}}}
        """
        let report = try decode(MxrAdminDoctorEnvelope.self, json).report
        #expect(!report.healthy)
        #expect(report.healthClassLabel == "Repair required")
        #expect(report.findings.count == 2)
        #expect(report.findings[0].remediation == ["mxr doctor --reindex"])
        #expect(report.findings[1].remediation.isEmpty)
        #expect(!report.index_exists)
        #expect(report.database_size_bytes == 2048)
        #expect(report.recommended_next_steps.count == 1)
    }

    @Test func parsesJSONAndPlainLogLines() {
        let json = #"{"timestamp":"2026-12-17T10:00:00Z","level":"warn","fields":{"message":"sync slow"},"target":"mxr"}"#
        let parsed = MxrAdminLogLine.parse(json, index: 0)
        #expect(parsed.level == "WARN")
        #expect(parsed.timestamp == "2026-12-17T10:00:00Z")
        #expect(parsed.message == "sync slow")

        let flat = MxrAdminLogLine.parse(#"{"level":"info","message":"started"}"#, index: 1)
        #expect(flat.message == "started")

        let plain = MxrAdminLogLine.parse("plain text line", index: 2)
        #expect(plain.level == nil)
        #expect(plain.message == "plain text line")
    }

    @Test func decodesEventsWithUnixSeconds() throws {
        let json = """
        {"kind":"EventLogEntries","entries":[{"timestamp":1765965600,"level":"error","category":"sync",
          "account_id":null,"message_id":null,"rule_id":null,"summary":"Sync failed","details":"timeout"}]}
        """
        let entries = try decode(MxrAdminEventsEnvelope.self, json).entries
        #expect(entries.count == 1)
        #expect(entries[0].date == Date(timeIntervalSince1970: 1_765_965_600))
        #expect(entries[0].details == "timeout")
    }

    @Test func decodesInvitesAndDecidesReplyVisibility() throws {
        let json = """
        {"invites":[
          {"id":"i1","account_id":"a","message_id":"m1","created_at":1,"updated_at":2,
           "metadata":{"method":"REQUEST","summary":"Planning","starts_at":"2026-12-18T09:00:00Z",
             "ends_at":"2026-12-18T10:00:00Z","location":"Room 4","status":null,
             "organizer":{"email":"lead@example.com","name":"Lead"},"attendees":[],"rsvp_requested":true,
             "warnings":[],"viewer_partstat":"needs_action"}},
          {"id":"i2","account_id":"a","message_id":"m2","created_at":1,"updated_at":2,
           "metadata":{"method":"CANCEL","summary":null,"attendees":[],"rsvp_requested":false,"warnings":[]}},
          {"id":"i3","account_id":"a","message_id":"m3","created_at":1,"updated_at":2,
           "metadata":{"method":"REQUEST","summary":"Lunch","attendees":[],"rsvp_requested":true,"warnings":[],
             "viewer_partstat":"accepted","is_update":true}}
        ]}
        """
        let invites = try decode(MxrInvitesEnvelope.self, json).invites
        #expect(invites.count == 3)
        let open = invites[0].metadata
        #expect(open.canReply)
        #expect(open.trailLabel == "Needs reply")
        #expect(open.detailLine.contains("Room 4"))
        #expect(open.detailLine.hasSuffix("Organizer lead@example.com"))
        let cancelled = invites[1].metadata
        #expect(cancelled.isCancelled)
        #expect(!cancelled.canReply)
        #expect(cancelled.title == "(no title)")
        #expect(cancelled.trailLabel == "Cancelled")
        let answered = invites[2].metadata
        #expect(!answered.canReply)
        #expect(answered.trailLabel == "Updated")
        #expect(MxrInviteMetadata(method: "request", status: "cancelled").isCancelled)
        #expect(MxrInviteMetadata(starts_at: "not a date").whenText == "not a date")
    }

    @Test func decodesInviteReplyPreview() throws {
        let json = """
        {"status":"preview","preview":{"message_id":"m1","action":"accept","attendee_email":"me@example.com",
          "organizer_email":"lead@example.com","subject":"Accepted: Planning","body_text":"See you there",
          "ics":"BEGIN:VCALENDAR","warnings":["No end time"]}}
        """
        let resp = try decode(MxrInviteReplyResponse.self, json)
        #expect(resp.status == "preview")
        #expect(resp.preview?.organizer_email == "lead@example.com")
        #expect(resp.preview?.warnings == ["No end time"])
        let sent = try decode(MxrInviteReplyResponse.self, #"{"status":"sent","result":{"message_id":"m1"}}"#)
        #expect(sent.preview == nil)
    }

    @Test func decodesRecoveryStatusAndAction() throws {
        let statusJSON = """
        {"kind":"RecoveryStatus","recovery":{"workspace_id":"w","recovery_generation":"g2","restore_pending":false,
          "source_owner_stopped":true,"retired_intentions":3,
          "retained_intentions":[{"original_id":"o1","kind":"send","account_id":null,"original_state":"queued","outcome_reference":null}],
          "held_drafts":[{"draft_id":"d1","account_id":"a","revision":4,"subject":"Hello","prepared_draft_id":null},
                         {"draft_id":"d2","account_id":"a","revision":1,"subject":"","prepared_draft_id":"d9"}]}}
        """
        let status = try decode(MxrRecoveryStatusEnvelope.self, statusJSON).recovery
        #expect(status.needsAttention)
        #expect(status.countsLine == "1 retained intention, 2 held original drafts, 3 retired intentions.")
        #expect(status.canPrepare(status.held_drafts[0]))
        #expect(!status.canPrepare(status.held_drafts[1]))

        let actionJSON = """
        {"kind":"RecoveryAction","action":{"dry_run":true,
          "status":{"workspace_id":"w","recovery_generation":"g2","restore_pending":false,"source_owner_stopped":true,
            "retired_intentions":0,"retained_intentions":[],"held_drafts":[]},
          "prepared_draft":{"id":"new","account_id":"a","reply_headers":null,"to":[{"name":"Sam","email":"sam@example.com"}],
            "cc":[],"bcc":[],"subject":"Hello","body_markdown":"Hi Sam","attachments":["/tmp/report.pdf"],
            "created_at":"2026-12-17T10:00:00Z","updated_at":"2026-12-17T10:00:00Z"}}}
        """
        let action = try decode(MxrRecoveryActionEnvelope.self, actionJSON).action
        #expect(action.dry_run)
        #expect(!action.status.needsAttention)
        let draft = try #require(action.prepared_draft)
        #expect(draft.to.first?.email == "sam@example.com")
        #expect(draft.body == "Hi Sam")
        #expect(draft.attachments == ["report.pdf"])
    }

    @Test func workspaceConflictDetectionCoversBothErrorShapes() {
        #expect(MxrAPIError.workspaceConflict("x").isWorkspaceConflict)
        #expect(MxrAPIError.serverError(status: 400, code: "workspace_conflict", message: "x").isWorkspaceConflict)
        #expect(!MxrAPIError.serverError(status: 400, code: "invalid_request", message: "x").isWorkspaceConflict)
    }
}
