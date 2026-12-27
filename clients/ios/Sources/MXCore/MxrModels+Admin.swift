import Foundation

private extension KeyedDecodingContainer {
    func lenient<T: Decodable>(_ type: T.Type, _ key: Key, _ fallback: T) -> T {
        (try? decodeIfPresent(type, forKey: key)) ?? fallback
    }

    func optional<T: Decodable>(_ type: T.Type, _ key: Key) -> T? {
        (try? decodeIfPresent(type, forKey: key)) ?? nil
    }
}

public struct MxrJobProgress: Codable, Sendable, Equatable {
    public let total: UInt32
    public let completed: UInt32
    public let succeeded: UInt32
    public let skipped: UInt32
    public let failed: UInt32

    public init(total: UInt32 = 0, completed: UInt32 = 0, succeeded: UInt32 = 0, skipped: UInt32 = 0, failed: UInt32 = 0) {
        self.total = total
        self.completed = completed
        self.succeeded = succeeded
        self.skipped = skipped
        self.failed = failed
    }

    enum CodingKeys: String, CodingKey {
        case total, completed, succeeded, skipped, failed
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        total = c.lenient(UInt32.self, .total, 0)
        completed = c.lenient(UInt32.self, .completed, 0)
        succeeded = c.lenient(UInt32.self, .succeeded, 0)
        skipped = c.lenient(UInt32.self, .skipped, 0)
        failed = c.lenient(UInt32.self, .failed, 0)
    }
}

public struct MxrJob: Decodable, Sendable, Identifiable, Equatable {
    public var id: String { job_id }
    public let job_id: String
    public let kind: String
    public let status: String
    public let progress: MxrJobProgress
    public let undo_ids: [String]
    public let error: String?
    public let started_at: Int64
    public let finished_at: Int64?
    public let undo_id_count: UInt32
    public let failure_count: UInt32

    enum CodingKeys: String, CodingKey {
        case job_id, kind, status, progress, undo_ids, error, started_at, finished_at, undo_id_count, failure_count
    }

    public init(
        job_id: String,
        kind: String,
        status: String,
        progress: MxrJobProgress,
        undo_ids: [String] = [],
        error: String? = nil,
        started_at: Int64,
        finished_at: Int64? = nil,
        undo_id_count: UInt32 = 0,
        failure_count: UInt32 = 0
    ) {
        self.job_id = job_id
        self.kind = kind
        self.status = status
        self.progress = progress
        self.undo_ids = undo_ids
        self.error = error
        self.started_at = started_at
        self.finished_at = finished_at
        self.undo_id_count = undo_id_count
        self.failure_count = failure_count
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        job_id = try c.decode(String.self, forKey: .job_id)
        kind = c.lenient(String.self, .kind, "job")
        status = c.lenient(String.self, .status, "queued")
        progress = c.lenient(MxrJobProgress.self, .progress, MxrJobProgress())
        undo_ids = c.lenient([String].self, .undo_ids, [])
        error = c.optional(String.self, .error)
        started_at = c.lenient(Int64.self, .started_at, 0)
        finished_at = c.optional(Int64.self, .finished_at)
        undo_id_count = c.lenient(UInt32.self, .undo_id_count, 0)
        failure_count = c.lenient(UInt32.self, .failure_count, 0)
    }

    public var isActive: Bool { status == "queued" || status == "running" }

    public var title: String { kind.replacingOccurrences(of: "_", with: " ") }

    public var startedDate: Date { Date(timeIntervalSince1970: TimeInterval(started_at) / 1000) }

    public var fraction: Double {
        guard progress.total > 0 else { return status == "succeeded" ? 1 : 0 }
        return min(1, Double(progress.completed) / Double(progress.total))
    }

    public var statusLabel: String {
        switch status {
        case "queued": "Queued"
        case "running": "Running"
        case "succeeded": "Done"
        case "failed": "Failed"
        default: status.capitalized
        }
    }

    public func progressLine(now: Date = .now) -> String {
        let percent = Int((fraction * 100).rounded())
        var parts = ["\(progress.completed) of \(progress.total) messages (\(percent)%)", "\(progress.succeeded) done"]
        if progress.skipped > 0 { parts.append("\(progress.skipped) skipped") }
        let failed = max(progress.failed, failure_count)
        if failed > 0 { parts.append("\(failed) failed") }
        parts.append("started \(MXDate.relativeShort(startedDate, now: now))")
        let undo = max(UInt32(undo_ids.count), undo_id_count)
        if undo > 0 { parts.append(undo == 1 ? "1 undo id" : "\(undo) undo ids") }
        return parts.joined(separator: " · ")
    }
}

public struct MxrJobsEnvelope: Decodable, Sendable {
    public let jobs: [MxrJob]

    enum CodingKeys: String, CodingKey { case jobs }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        jobs = c.lenient([MxrJob].self, .jobs, [])
    }
}

public enum MxrAdminFeatureHealth: Decodable, Sendable, Equatable {
    case healthy
    case degraded(reason: String)
    case disabled
    case unknown(String)

    enum CodingKeys: String, CodingKey { case status, reason }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let status = c.lenient(String.self, .status, "")
        switch status {
        case "healthy": self = .healthy
        case "degraded": self = .degraded(reason: c.lenient(String.self, .reason, ""))
        case "disabled": self = .disabled
        default: self = .unknown(status)
        }
    }

    public var label: String {
        switch self {
        case .healthy: "Healthy"
        case .degraded: "Degraded"
        case .disabled: "Off"
        case .unknown(let raw): raw.isEmpty ? "Unknown" : raw.capitalized
        }
    }

    public var reason: String? {
        if case .degraded(let reason) = self, !reason.isEmpty { return reason }
        return nil
    }
}

public struct MxrAdminFeatureEntry: Sendable, Identifiable, Equatable {
    public var id: String { key }
    public let key: String
    public let title: String
    public let health: MxrAdminFeatureHealth
}

public struct MxrAdminFeatureHealthReport: Decodable, Sendable, Equatable {
    public let entries: [MxrAdminFeatureEntry]

    static let titles: [(String, String)] = [
        ("search", "Search"),
        ("semantic", "Semantic search"),
        ("summarize", "Summaries"),
        ("relationship_profile", "Relationship profiles"),
        ("commitments", "Commitments"),
        ("draft_assist", "Draft help"),
        ("voice_match", "Voice match"),
        ("humanizer", "Plain style")
    ]

    public init(from decoder: Decoder) throws {
        let raw = (try? decoder.singleValueContainer().decode([String: MxrAdminFeatureHealth].self)) ?? [:]
        var result: [MxrAdminFeatureEntry] = []
        for (key, title) in Self.titles {
            if let health = raw[key] {
                result.append(MxrAdminFeatureEntry(key: key, title: title, health: health))
            }
        }
        for key in raw.keys.sorted() where !Self.titles.contains(where: { $0.0 == key }) {
            if let health = raw[key] {
                result.append(MxrAdminFeatureEntry(key: key, title: key.replacingOccurrences(of: "_", with: " ").capitalized, health: health))
            }
        }
        entries = result
    }
}

public struct MxrAdminSyncStatus: Decodable, Sendable, Identifiable, Equatable {
    public var id: String { account_id }
    public let account_id: String
    public let account_name: String
    public let last_attempt_at: String?
    public let last_success_at: String?
    public let last_error: String?
    public let consecutive_failures: UInt32
    public let sync_in_progress: Bool
    public let healthy: Bool

    enum CodingKeys: String, CodingKey {
        case account_id, account_name, last_attempt_at, last_success_at, last_error, consecutive_failures, sync_in_progress, healthy
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = c.lenient(String.self, .account_id, "")
        account_name = c.lenient(String.self, .account_name, "Account")
        last_attempt_at = c.optional(String.self, .last_attempt_at)
        last_success_at = c.optional(String.self, .last_success_at)
        last_error = c.optional(String.self, .last_error)
        consecutive_failures = c.lenient(UInt32.self, .consecutive_failures, 0)
        sync_in_progress = c.lenient(Bool.self, .sync_in_progress, false)
        healthy = c.lenient(Bool.self, .healthy, true)
    }

    public var stateLabel: String {
        if sync_in_progress { return "Syncing" }
        return healthy ? "Healthy" : "Failing"
    }

    public func detailLine(now: Date = .now) -> String {
        if let last_error, !last_error.isEmpty { return last_error }
        var parts: [String] = []
        if let raw = last_success_at {
            if let date = MxrJSON.parseDate(raw) {
                parts.append("last synced \(MXDate.relativeShort(date, now: now))")
            } else {
                parts.append("last synced \(raw)")
            }
        } else {
            parts.append("not synced yet")
        }
        if consecutive_failures > 0 {
            parts.append(consecutive_failures == 1 ? "1 failure in a row" : "\(consecutive_failures) failures in a row")
        }
        return parts.joined(separator: " · ")
    }
}

public struct MxrAdminStatusFull: Decodable, Sendable {
    public let recovery_supported: Bool
    public let uptime_secs: UInt64
    public let accounts: [String]
    public let total_messages: UInt32
    public let daemon_pid: UInt32?
    public let sync_statuses: [MxrAdminSyncStatus]
    public let protocol_version: UInt32?
    public let daemon_version: String?
    public let daemon_build_id: String?
    public let repair_required: Bool
    public let degraded: Bool
    public let feature_health: MxrAdminFeatureHealthReport?
    public let instance: String?
    public let is_demo: Bool

    enum CodingKeys: String, CodingKey {
        case recovery_supported, uptime_secs, accounts, total_messages, daemon_pid, sync_statuses
        case protocol_version, daemon_version, daemon_build_id, repair_required, degraded, feature_health, instance, is_demo
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        recovery_supported = c.lenient(Bool.self, .recovery_supported, false)
        uptime_secs = c.lenient(UInt64.self, .uptime_secs, 0)
        accounts = c.lenient([String].self, .accounts, [])
        total_messages = c.lenient(UInt32.self, .total_messages, 0)
        daemon_pid = c.optional(UInt32.self, .daemon_pid)
        sync_statuses = c.lenient([MxrAdminSyncStatus].self, .sync_statuses, [])
        protocol_version = c.optional(UInt32.self, .protocol_version)
        daemon_version = c.optional(String.self, .daemon_version)
        daemon_build_id = c.optional(String.self, .daemon_build_id)
        repair_required = c.lenient(Bool.self, .repair_required, false)
        degraded = c.lenient(Bool.self, .degraded, false)
        feature_health = c.optional(MxrAdminFeatureHealthReport.self, .feature_health)
        instance = c.optional(String.self, .instance)
        is_demo = c.lenient(Bool.self, .is_demo, false)
    }

    public var healthLabel: String {
        if repair_required { return "Repair required" }
        if degraded { return "Degraded" }
        return "Healthy"
    }

    public static func uptimeText(_ seconds: UInt64) -> String {
        let hours = seconds / 3600
        let minutes = (seconds % 3600) / 60
        if hours >= 24 {
            return "\(hours / 24)d \(hours % 24)h"
        }
        return "\(hours)h \(minutes)m"
    }
}

public struct MxrAdminDoctorFinding: Decodable, Sendable, Identifiable, Equatable {
    public let id = UUID()
    public let category: String
    public let severity: String
    public let message: String
    public let remediation: [String]

    enum CodingKeys: String, CodingKey { case category, severity, message, remediation }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        category = c.lenient(String.self, .category, "generic")
        severity = c.lenient(String.self, .severity, "info")
        message = c.lenient(String.self, .message, "")
        remediation = c.lenient([String].self, .remediation, [])
    }

    public static func == (lhs: MxrAdminDoctorFinding, rhs: MxrAdminDoctorFinding) -> Bool {
        lhs.category == rhs.category && lhs.severity == rhs.severity && lhs.message == rhs.message && lhs.remediation == rhs.remediation
    }
}

public struct MxrAdminDoctorReport: Decodable, Sendable {
    public let healthy: Bool
    public let health_class: String
    public let lexical_index_freshness: String
    public let semantic_index_freshness: String
    public let findings: [MxrAdminDoctorFinding]
    public let database_size_bytes: UInt64
    public let index_size_bytes: UInt64
    public let log_size_bytes: UInt64
    public let index_exists: Bool
    public let database_exists: Bool
    public let daemon_running: Bool
    public let restart_required: Bool
    public let repair_required: Bool
    public let recommended_next_steps: [String]

    enum CodingKeys: String, CodingKey {
        case healthy, health_class, lexical_index_freshness, semantic_index_freshness, findings
        case database_size_bytes, index_size_bytes, log_size_bytes, index_exists, database_exists
        case daemon_running, restart_required, repair_required, recommended_next_steps
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        healthy = c.lenient(Bool.self, .healthy, false)
        health_class = c.lenient(String.self, .health_class, "healthy")
        lexical_index_freshness = c.lenient(String.self, .lexical_index_freshness, "unknown")
        semantic_index_freshness = c.lenient(String.self, .semantic_index_freshness, "unknown")
        findings = c.lenient([MxrAdminDoctorFinding].self, .findings, [])
        database_size_bytes = c.lenient(UInt64.self, .database_size_bytes, 0)
        index_size_bytes = c.lenient(UInt64.self, .index_size_bytes, 0)
        log_size_bytes = c.lenient(UInt64.self, .log_size_bytes, 0)
        index_exists = c.lenient(Bool.self, .index_exists, false)
        database_exists = c.lenient(Bool.self, .database_exists, false)
        daemon_running = c.lenient(Bool.self, .daemon_running, false)
        restart_required = c.lenient(Bool.self, .restart_required, false)
        repair_required = c.lenient(Bool.self, .repair_required, false)
        recommended_next_steps = c.lenient([String].self, .recommended_next_steps, [])
    }

    public var healthClassLabel: String {
        switch health_class {
        case "healthy": "Healthy"
        case "degraded": "Degraded"
        case "restart_required": "Restart required"
        case "repair_required": "Repair required"
        default: health_class.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }
}

public struct MxrAdminDoctorEnvelope: Decodable, Sendable {
    public let report: MxrAdminDoctorReport
}

public struct MxrAdminBugReport: Decodable, Sendable {
    public let content: String
}

public struct MxrAdminLogLine: Sendable, Identifiable, Equatable {
    public let id: Int
    public let raw: String
    public let timestamp: String?
    public let level: String?
    public let message: String

    public static func parse(_ raw: String, index: Int) -> MxrAdminLogLine {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.hasPrefix("{"),
              let data = trimmed.data(using: .utf8),
              let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            return MxrAdminLogLine(id: index, raw: raw, timestamp: nil, level: nil, message: raw)
        }
        let fields = object["fields"] as? [String: Any]
        let message = (fields?["message"] as? String) ?? (object["message"] as? String) ?? raw
        return MxrAdminLogLine(
            id: index,
            raw: raw,
            timestamp: object["timestamp"] as? String,
            level: (object["level"] as? String)?.uppercased(),
            message: message
        )
    }
}

public struct MxrAdminLogLinesEnvelope: Decodable, Sendable {
    public let lines: [String]

    enum CodingKeys: String, CodingKey { case lines }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        lines = c.lenient([String].self, .lines, [])
    }
}

public struct MxrAdminEventEntry: Decodable, Sendable, Identifiable, Equatable {
    public var id: String { "\(timestamp)-\(category)-\(summary)-\(message_id ?? "")" }
    public let timestamp: Int64
    public let level: String
    public let category: String
    public let account_id: String?
    public let message_id: String?
    public let rule_id: String?
    public let summary: String
    public let details: String?

    enum CodingKeys: String, CodingKey {
        case timestamp, level, category, account_id, message_id, rule_id, summary, details
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        timestamp = c.lenient(Int64.self, .timestamp, 0)
        level = c.lenient(String.self, .level, "info")
        category = c.lenient(String.self, .category, "")
        account_id = c.optional(String.self, .account_id)
        message_id = c.optional(String.self, .message_id)
        rule_id = c.optional(String.self, .rule_id)
        summary = c.lenient(String.self, .summary, "")
        details = c.optional(String.self, .details)
    }

    public var date: Date { Date(timeIntervalSince1970: TimeInterval(timestamp)) }
}

public struct MxrAdminEventsEnvelope: Decodable, Sendable {
    public let entries: [MxrAdminEventEntry]

    enum CodingKeys: String, CodingKey { case entries }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        entries = c.lenient([MxrAdminEventEntry].self, .entries, [])
    }
}

public struct MxrInvitePerson: Decodable, Sendable, Equatable {
    public let email: String
    public let name: String?
}

public struct MxrInviteMetadata: Decodable, Sendable, Equatable {
    public let uid: String?
    public let recurrence_id: String?
    public let method: String?
    public let summary: String?
    public let starts_at: String?
    public let ends_at: String?
    public let starts_at_utc: String?
    public let ends_at_utc: String?
    public let all_day: Bool
    public let location: String?
    public let status: String?
    public let organizer: MxrInvitePerson?
    public let rsvp_requested: Bool
    public let viewer_partstat: String?
    public let is_update: Bool

    enum CodingKeys: String, CodingKey {
        case uid, recurrence_id, method, summary, starts_at, ends_at, starts_at_utc, ends_at_utc, all_day, location, status, organizer, rsvp_requested, viewer_partstat, is_update
    }

    public init(
        uid: String? = nil,
        recurrence_id: String? = nil,
        method: String? = nil,
        summary: String? = nil,
        starts_at: String? = nil,
        ends_at: String? = nil,
        starts_at_utc: String? = nil,
        ends_at_utc: String? = nil,
        all_day: Bool = false,
        location: String? = nil,
        status: String? = nil,
        organizer: MxrInvitePerson? = nil,
        rsvp_requested: Bool = false,
        viewer_partstat: String? = nil,
        is_update: Bool = false
    ) {
        self.uid = uid
        self.recurrence_id = recurrence_id
        self.method = method
        self.summary = summary
        self.starts_at = starts_at
        self.ends_at = ends_at
        self.starts_at_utc = starts_at_utc
        self.ends_at_utc = ends_at_utc
        self.all_day = all_day
        self.location = location
        self.status = status
        self.organizer = organizer
        self.rsvp_requested = rsvp_requested
        self.viewer_partstat = viewer_partstat
        self.is_update = is_update
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        uid = c.optional(String.self, .uid)
        recurrence_id = c.optional(String.self, .recurrence_id)
        method = c.optional(String.self, .method)
        summary = c.optional(String.self, .summary)
        starts_at = c.optional(String.self, .starts_at)
        ends_at = c.optional(String.self, .ends_at)
        starts_at_utc = c.optional(String.self, .starts_at_utc)
        ends_at_utc = c.optional(String.self, .ends_at_utc)
        all_day = c.lenient(Bool.self, .all_day, false)
        location = c.optional(String.self, .location)
        status = c.optional(String.self, .status)
        organizer = c.optional(MxrInvitePerson.self, .organizer)
        rsvp_requested = c.lenient(Bool.self, .rsvp_requested, false)
        viewer_partstat = c.optional(String.self, .viewer_partstat)
        is_update = c.lenient(Bool.self, .is_update, false)
    }

    public var isCancelled: Bool {
        method?.uppercased() == "CANCEL" || status?.uppercased() == "CANCELLED"
    }

    public var canReply: Bool {
        let m = method?.uppercased() ?? ""
        guard m.isEmpty || m == "REQUEST", !isCancelled else { return false }
        switch viewer_partstat {
        case nil, "needs_action", "delegated": return true
        default: return false
        }
    }

    public var partstatLabel: String? {
        switch viewer_partstat {
        case "accepted": "Accepted"
        case "tentative": "Maybe"
        case "declined": "Declined"
        case "needs_action": "Needs reply"
        case "delegated": "Delegated"
        default: nil
        }
    }

    public var trailLabel: String? {
        if isCancelled { return "Cancelled" }
        if is_update { return "Updated" }
        return partstatLabel
    }

    public var title: String {
        let trimmed = summary?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return trimmed.isEmpty ? "(no title)" : trimmed
    }

    public var whenText: String? {
        guard let start = starts_at, !start.isEmpty else { return nil }
        guard let startDate = MxrJSON.parseDate(start) else {
            if let end = ends_at, !end.isEmpty { return "\(start) to \(end)" }
            return start
        }
        let startText = startDate.formatted(date: .abbreviated, time: .shortened)
        guard let end = ends_at, !end.isEmpty else { return startText }
        guard let endDate = MxrJSON.parseDate(end) else { return "\(startText) to \(end)" }
        let sameDay = Calendar.current.isDate(startDate, inSameDayAs: endDate)
        let endText = sameDay ? endDate.formatted(date: .omitted, time: .shortened) : endDate.formatted(date: .abbreviated, time: .shortened)
        return "\(startText) to \(endText)"
    }

    public var detailLine: String {
        var parts: [String] = []
        if let whenText { parts.append(whenText) }
        if let location, !location.trimmingCharacters(in: .whitespaces).isEmpty { parts.append(location) }
        if let organizer, !organizer.email.isEmpty { parts.append("Organizer \(organizer.email)") }
        return parts.joined(separator: " · ")
    }
}

public struct MxrInvite: Decodable, Sendable, Identifiable, Equatable {
    public let id: String
    public let account_id: String
    public let message_id: String
    public let thread_id: String?
    public let metadata: MxrInviteMetadata
    public let created_at: Int64
    public let updated_at: Int64

    enum CodingKeys: String, CodingKey {
        case id, account_id, message_id, thread_id, metadata, created_at, updated_at
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        account_id = c.lenient(String.self, .account_id, "")
        message_id = try c.decode(String.self, forKey: .message_id)
        thread_id = c.optional(String.self, .thread_id).flatMap { $0.isEmpty ? nil : $0 }
        metadata = c.lenient(MxrInviteMetadata.self, .metadata, MxrInviteMetadata())
        created_at = c.lenient(Int64.self, .created_at, 0)
        updated_at = c.lenient(Int64.self, .updated_at, 0)
    }
}

public struct MxrInvitesEnvelope: Decodable, Sendable {
    public let invites: [MxrInvite]

    enum CodingKeys: String, CodingKey { case invites }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        invites = c.lenient([MxrInvite].self, .invites, [])
    }
}

public enum MxrInviteAction: String, Codable, Sendable, CaseIterable, Identifiable {
    case accept
    case tentative
    case decline

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .accept: "Accept"
        case .tentative: "Maybe"
        case .decline: "Decline"
        }
    }

    public var doneMessage: String {
        switch self {
        case .accept: "Accepted"
        case .tentative: "Marked maybe"
        case .decline: "Declined"
        }
    }

    public var identifierSuffix: String {
        switch self {
        case .accept: "accept"
        case .tentative: "maybe"
        case .decline: "decline"
        }
    }
}

public struct MxrInviteReplyPreview: Decodable, Sendable, Equatable {
    public let message_id: String
    public let action: String
    public let attendee_email: String
    public let organizer_email: String
    public let subject: String
    public let body_text: String
    public let warnings: [String]

    enum CodingKeys: String, CodingKey {
        case message_id, action, attendee_email, organizer_email, subject, body_text, warnings
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        message_id = c.lenient(String.self, .message_id, "")
        action = c.lenient(String.self, .action, "")
        attendee_email = c.lenient(String.self, .attendee_email, "")
        organizer_email = c.lenient(String.self, .organizer_email, "")
        subject = c.lenient(String.self, .subject, "")
        body_text = c.lenient(String.self, .body_text, "")
        warnings = c.lenient([String].self, .warnings, [])
    }
}

public struct MxrInviteReplyResponse: Decodable, Sendable {
    public let status: String
    public let preview: MxrInviteReplyPreview?

    enum CodingKeys: String, CodingKey { case status, preview }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        status = c.lenient(String.self, .status, "")
        preview = c.optional(MxrInviteReplyPreview.self, .preview)
    }
}

public struct MxrRecoveryRetainedIntent: Decodable, Sendable, Identifiable, Equatable {
    public var id: String { original_id }
    public let original_id: String
    public let kind: String
    public let account_id: String?
    public let original_state: String
    public let outcome_reference: String?

    enum CodingKeys: String, CodingKey { case original_id, kind, account_id, original_state, outcome_reference }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        original_id = c.lenient(String.self, .original_id, "")
        kind = c.lenient(String.self, .kind, "")
        account_id = c.optional(String.self, .account_id)
        original_state = c.lenient(String.self, .original_state, "")
        outcome_reference = c.optional(String.self, .outcome_reference)
    }
}

public struct MxrRecoveryHeldDraft: Decodable, Sendable, Identifiable, Equatable {
    public var id: String { draft_id }
    public let draft_id: String
    public let account_id: String
    public let revision: Int64
    public let subject: String
    public let prepared_draft_id: String?

    enum CodingKeys: String, CodingKey { case draft_id, account_id, revision, subject, prepared_draft_id }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        draft_id = try c.decode(String.self, forKey: .draft_id)
        account_id = c.lenient(String.self, .account_id, "")
        revision = c.lenient(Int64.self, .revision, 0)
        subject = c.lenient(String.self, .subject, "")
        prepared_draft_id = c.optional(String.self, .prepared_draft_id)
    }
}

public struct MxrRecoveryStatus: Decodable, Sendable, Equatable {
    public let workspace_id: String
    public let recovery_generation: String
    public let restore_pending: Bool
    public let source_owner_stopped: Bool
    public let retired_intentions: UInt64
    public let retained_intentions: [MxrRecoveryRetainedIntent]
    public let held_drafts: [MxrRecoveryHeldDraft]

    enum CodingKeys: String, CodingKey {
        case workspace_id, recovery_generation, restore_pending, source_owner_stopped
        case retired_intentions, retained_intentions, held_drafts
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        workspace_id = c.lenient(String.self, .workspace_id, "")
        recovery_generation = c.lenient(String.self, .recovery_generation, "")
        restore_pending = c.lenient(Bool.self, .restore_pending, false)
        source_owner_stopped = c.lenient(Bool.self, .source_owner_stopped, false)
        retired_intentions = c.lenient(UInt64.self, .retired_intentions, 0)
        retained_intentions = c.lenient([MxrRecoveryRetainedIntent].self, .retained_intentions, [])
        held_drafts = c.lenient([MxrRecoveryHeldDraft].self, .held_drafts, [])
    }

    public var needsAttention: Bool {
        restore_pending || !held_drafts.isEmpty || !retained_intentions.isEmpty
    }

    public var countsLine: String {
        func plural(_ n: Int, _ word: String) -> String { n == 1 ? "1 \(word)" : "\(n) \(word)s" }
        return [
            plural(retained_intentions.count, "retained intention"),
            plural(held_drafts.count, "held original draft"),
            plural(Int(retired_intentions), "retired intention")
        ].joined(separator: ", ") + "."
    }

    public func canPrepare(_ draft: MxrRecoveryHeldDraft) -> Bool {
        draft.prepared_draft_id == nil && source_owner_stopped && !restore_pending
    }
}

public struct MxrRecoveryStatusEnvelope: Decodable, Sendable {
    public let recovery: MxrRecoveryStatus
}

public struct MxrRecoveryDraft: Decodable, Sendable, Equatable {
    public let id: String
    public let to: [MxrAddress]
    public let cc: [MxrAddress]
    public let bcc: [MxrAddress]
    public let subject: String
    public let body: String
    public let attachments: [String]

    enum CodingKeys: String, CodingKey {
        case id, to, cc, bcc, subject, body_markdown, body_text, body_html, attachments, managed_attachments
    }

    private struct Managed: Decodable { let filename: String? }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = c.lenient(String.self, .id, "")
        to = c.lenient([MxrAddress].self, .to, [])
        cc = c.lenient([MxrAddress].self, .cc, [])
        bcc = c.lenient([MxrAddress].self, .bcc, [])
        subject = c.lenient(String.self, .subject, "")
        body = c.optional(String.self, .body_markdown) ?? c.optional(String.self, .body_text) ?? c.optional(String.self, .body_html) ?? ""
        let paths = c.lenient([String].self, .attachments, [])
        let managed = c.lenient([Managed].self, .managed_attachments, []).compactMap(\.filename)
        attachments = paths.map { ($0 as NSString).lastPathComponent } + managed
    }
}

public struct MxrRecoveryAction: Decodable, Sendable {
    public let status: MxrRecoveryStatus
    public let prepared_draft: MxrRecoveryDraft?
    public let dry_run: Bool

    enum CodingKeys: String, CodingKey { case status, prepared_draft, dry_run }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        status = try c.decode(MxrRecoveryStatus.self, forKey: .status)
        prepared_draft = c.optional(MxrRecoveryDraft.self, .prepared_draft)
        dry_run = c.lenient(Bool.self, .dry_run, true)
    }
}

public struct MxrRecoveryActionEnvelope: Decodable, Sendable {
    public let action: MxrRecoveryAction
}
