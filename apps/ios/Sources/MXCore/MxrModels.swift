import Foundation

public enum MxrJSON {
    public static func makeDecoder() -> JSONDecoder {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .custom { decoder in
            let container = try decoder.singleValueContainer()
            let string = try container.decode(String.self)
            if let date = parseDate(string) {
                return date
            }
            throw DecodingError.dataCorruptedError(
                in: container,
                debugDescription: "Invalid date string: \(string)"
            )
        }
        return decoder
    }

    public static func makeEncoder() -> JSONEncoder {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        return encoder
    }

    public static func parseDate(_ string: String) -> Date? {
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = fractional.date(from: string) {
            return d
        }
        let standard = ISO8601DateFormatter()
        standard.formatOptions = [.withInternetDateTime]
        if let d = standard.date(from: string) {
            return d
        }
        let dayOnly = DateFormatter()
        dayOnly.locale = Locale(identifier: "en_US_POSIX")
        dayOnly.timeZone = TimeZone(secondsFromGMT: 0)
        dayOnly.dateFormat = "yyyy-MM-dd"
        return dayOnly.date(from: string)
    }
}

public struct MxrHealthResponse: Codable, Sendable {
    public let service: String
    public let protocol_version: Int
    public let min_protocol_version: Int
    public let profile_id: String?
}

public struct MxrWorkspaceIdentity: Codable, Sendable, Equatable {
    public let workspace_id: String
    public let recovery_generation: String
}

public struct MxrRemoteReadyResponse: Codable, Sendable {
    public let protocol_version: Int
    public let min_protocol_version: Int
    public let host_id: String
    public let workspace: MxrWorkspaceIdentity
    public let client_id: String
    public let capabilities: [String]
    public let accepting_mail: Bool
    public let shutdown_deadline_at: Date?
    public let boot_id: String?
    public let web_enabled: Bool?

    enum CodingKeys: String, CodingKey {
        case protocol_version, min_protocol_version, host_id, workspace, client_id
        case capabilities, accepting_mail, shutdown_deadline_at, boot_id, web_enabled
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        protocol_version = try c.decodeIfPresent(Int.self, forKey: .protocol_version) ?? 38
        min_protocol_version = try c.decodeIfPresent(Int.self, forKey: .min_protocol_version) ?? 36
        host_id = try c.decodeIfPresent(String.self, forKey: .host_id) ?? ""
        workspace = try c.decode(MxrWorkspaceIdentity.self, forKey: .workspace)
        client_id = try c.decodeIfPresent(String.self, forKey: .client_id) ?? ""
        capabilities = try c.decodeIfPresent([String].self, forKey: .capabilities) ?? []
        accepting_mail = try c.decodeIfPresent(Bool.self, forKey: .accepting_mail) ?? true
        shutdown_deadline_at = try c.decodeIfPresent(Date.self, forKey: .shutdown_deadline_at)
        boot_id = try c.decodeIfPresent(String.self, forKey: .boot_id)
        web_enabled = try c.decodeIfPresent(Bool.self, forKey: .web_enabled)
    }
}

public struct MxrAdminStatusResponse: Codable, Sendable {
    public let uptime_secs: UInt64?
    public let accounts: [String]?
    public let total_messages: UInt64?
    public let protocol_version: Int?
    public let is_demo: Bool?
}

public struct MxrAccountsEnvelope: Codable, Sendable {
    public let accounts: [MxrAccountSummary]
}

public struct MxrAccountIdentity: Codable, Sendable, Equatable {
    public let color: String?
    public let tag: String?
}

public struct MxrAccountSummary: Codable, Sendable, Identifiable, Equatable {
    public let id: String
    public let name: String
    public let email: String
    public let provider: String?
    public let tag: String?
    public let color_slot: String?
    public let enabled: Bool

    enum CodingKeys: String, CodingKey {
        case id, account_id, name, display_name, email, address, provider, provider_kind, tag, color_slot, slot, identity, enabled
    }

    public init(
        id: String,
        name: String,
        email: String,
        provider: String? = nil,
        tag: String? = nil,
        color_slot: String? = nil,
        enabled: Bool = true
    ) {
        self.id = id
        self.name = name
        self.email = email
        self.provider = provider
        self.tag = tag
        self.color_slot = color_slot
        self.enabled = enabled
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id)
            ?? c.decodeIfPresent(String.self, forKey: .account_id)
            ?? UUID().uuidString
        let rawEmail = try c.decodeIfPresent(String.self, forKey: .email)
            ?? c.decodeIfPresent(String.self, forKey: .address)
            ?? ""
        email = rawEmail
        name = try c.decodeIfPresent(String.self, forKey: .name)
            ?? c.decodeIfPresent(String.self, forKey: .display_name)
            ?? rawEmail
        provider = try c.decodeIfPresent(String.self, forKey: .provider_kind)
            ?? c.decodeIfPresent(String.self, forKey: .provider)
        let identity = try c.decodeIfPresent(MxrAccountIdentity.self, forKey: .identity)
        let topTag = try c.decodeIfPresent(String.self, forKey: .tag)
        let topSlot = try c.decodeIfPresent(String.self, forKey: .color_slot)
        let altSlot = try c.decodeIfPresent(String.self, forKey: .slot)
        tag = identity?.tag ?? topTag
        color_slot = identity?.color ?? topSlot ?? altSlot
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(name, forKey: .name)
        try c.encode(email, forKey: .email)
        try c.encodeIfPresent(provider, forKey: .provider)
        try c.encodeIfPresent(tag, forKey: .tag)
        try c.encodeIfPresent(color_slot, forKey: .color_slot)
        try c.encode(enabled, forKey: .enabled)
    }

    public var shortTag: String {
        if let tag, !tag.isEmpty { return tag }
        let base = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if let first = base.first { return String(first).uppercased() }
        return "M"
    }
}

public struct MxrAddress: Codable, Sendable, Equatable, Hashable {
    public let name: String?
    public let email: String

    public init(name: String? = nil, email: String) {
        self.name = name
        self.email = email
    }

    public var displayName: String {
        if let name, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return name
        }
        return email
    }
}

public struct MxrPendingPairing: Codable, Sendable {
    public let request_id: String
    public let challenge: String
    public let expires_at: Date?
    public let name: String?
    public let capabilities: [String]

    enum CodingKeys: String, CodingKey {
        case request_id, challenge, expires_at, name, capabilities
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        request_id = try c.decode(String.self, forKey: .request_id)
        challenge = try c.decode(String.self, forKey: .challenge)
        expires_at = try c.decodeIfPresent(Date.self, forKey: .expires_at)
        name = try c.decodeIfPresent(String.self, forKey: .name)
        capabilities = try c.decodeIfPresent([String].self, forKey: .capabilities) ?? []
    }
}

public struct MxrRegisteredClient: Codable, Sendable {
    public let client_id: String
    public let name: String
    public let capabilities: [String]
    public let created_at: Date?
    public let expires_at: Date?
    public let revoked_at: Date?

    enum CodingKeys: String, CodingKey {
        case client_id, name, capabilities, created_at, expires_at, revoked_at
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        client_id = try c.decode(String.self, forKey: .client_id)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? "iPhone"
        capabilities = try c.decodeIfPresent([String].self, forKey: .capabilities) ?? []
        created_at = try c.decodeIfPresent(Date.self, forKey: .created_at)
        expires_at = try c.decodeIfPresent(Date.self, forKey: .expires_at)
        revoked_at = try c.decodeIfPresent(Date.self, forKey: .revoked_at)
    }
}

public struct MxrPairingOuterEnvelope: Codable, Sendable {
    public let kind: String?
    public let response: MxrPairingInnerResponse?
}

public struct MxrPairingInnerResponse: Codable, Sendable {
    public let result: String?
    public let pairing: MxrPendingPairing?
    public let client: MxrRegisteredClient?
    public let status: String?
}

public struct MxrFreshnessEnvelope: Codable, Sendable {
    public let kind: String?
    public let freshness: MxrFreshnessData
}

public struct MxrFreshnessData: Codable, Sendable {
    public let generated_at: Date
    public let newest_message_at: Date?
    public let stale_after_secs: UInt64
    public let worst_account_id: String?
    public let accounts: [MxrAccountFreshness]

    enum CodingKeys: String, CodingKey {
        case generated_at, newest_message_at, stale_after_secs, worst_account_id, accounts
    }

    public init(
        generated_at: Date = .now,
        newest_message_at: Date? = nil,
        stale_after_secs: UInt64 = 900,
        worst_account_id: String? = nil,
        accounts: [MxrAccountFreshness] = []
    ) {
        self.generated_at = generated_at
        self.newest_message_at = newest_message_at
        self.stale_after_secs = stale_after_secs
        self.worst_account_id = worst_account_id
        self.accounts = accounts
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        generated_at = try c.decodeIfPresent(Date.self, forKey: .generated_at) ?? .now
        newest_message_at = try c.decodeIfPresent(Date.self, forKey: .newest_message_at)
        stale_after_secs = try c.decodeIfPresent(UInt64.self, forKey: .stale_after_secs) ?? 900
        worst_account_id = try c.decodeIfPresent(String.self, forKey: .worst_account_id)
        accounts = try c.decodeIfPresent([MxrAccountFreshness].self, forKey: .accounts) ?? []
    }
}

public struct MxrAccountFreshness: Codable, Sendable, Identifiable {
    public var id: String { account_id }
    public let account_id: String
    public let account_name: String
    public let label: String
    public let newest_message_at: Date?
    public let last_sync_ok_at: Date?
    public let sync_in_progress: Bool
    public let health: String
    public let last_sync_error: MxrSyncError?

    enum CodingKeys: String, CodingKey {
        case account_id, account_name, label, newest_message_at, last_sync_ok_at
        case sync_in_progress, health, last_sync_error
    }

    public init(
        account_id: String,
        account_name: String,
        label: String,
        newest_message_at: Date?,
        last_sync_ok_at: Date?,
        sync_in_progress: Bool,
        health: String,
        last_sync_error: MxrSyncError? = nil
    ) {
        self.account_id = account_id
        self.account_name = account_name
        self.label = label
        self.newest_message_at = newest_message_at
        self.last_sync_ok_at = last_sync_ok_at
        self.sync_in_progress = sync_in_progress
        self.health = health
        self.last_sync_error = last_sync_error
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decode(String.self, forKey: .account_id)
        account_name = try c.decodeIfPresent(String.self, forKey: .account_name) ?? ""
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        newest_message_at = try c.decodeIfPresent(Date.self, forKey: .newest_message_at)
        last_sync_ok_at = try c.decodeIfPresent(Date.self, forKey: .last_sync_ok_at)
        sync_in_progress = try c.decodeIfPresent(Bool.self, forKey: .sync_in_progress) ?? false
        health = try c.decodeIfPresent(String.self, forKey: .health) ?? "ok"
        last_sync_error = try c.decodeIfPresent(MxrSyncError.self, forKey: .last_sync_error)
    }
}

public struct MxrSyncError: Codable, Sendable {
    public let kind: String
    public let message: String
    public let retry_at: Date?
    public let consecutive_failures: UInt32
}

public struct MxrRailEnvelope: Codable, Sendable {
    public let kind: String?
    public let rail: MxrRailData
}

public struct MxrRailData: Codable, Sendable {
    public let generated_at: Date
    public let entries: [MxrRailEntry]
    public let more: [MxrRailLink]

    enum CodingKeys: String, CodingKey { case generated_at, entries, more }

    public init(generated_at: Date = .now, entries: [MxrRailEntry] = [], more: [MxrRailLink] = []) {
        self.generated_at = generated_at
        self.entries = entries
        self.more = more
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        generated_at = try c.decodeIfPresent(Date.self, forKey: .generated_at) ?? .now
        entries = try c.decodeIfPresent([MxrRailEntry].self, forKey: .entries) ?? []
        more = try c.decodeIfPresent([MxrRailLink].self, forKey: .more) ?? []
    }
}

public struct MxrRailEntry: Codable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let key: String
    public let group: String
    public let count: UInt32?
    public let badge: UInt32?
    public let status: String
    public let header: String?
    public let quiet: UInt32?
}

public struct MxrRailLink: Codable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let key: String?
    public let note: String?
}

public struct MxrNowEnvelope: Codable, Sendable {
    public let kind: String?
    public let now: MxrNowData
}

public struct MxrPeopleSplit: Codable, Sendable {
    public let write_with: UInt32
    public let others: UInt32

    public init(write_with: UInt32 = 0, others: UInt32 = 0) {
        self.write_with = write_with
        self.others = others
    }
}

public struct MxrDeskRow: Codable, Sendable, Identifiable {
    public var id: String { thread_id }
    public let lane: String
    public let account_id: String
    public let thread_id: String
    public let message_id: String
    public let message_ids: [String]
    public let counterparty_email: String
    public let counterparty_name: String?
    public let subject: String
    public let reason: String
    public let since: Date
    public let age_seconds: Int64
    public let usual_seconds: Int64?
    public let usual_samples: UInt32
    public let overdue: Bool
    public let unread: Bool
    public let starred: Bool
    public let commitment_id: String?
    public let back_at: Date?

    enum CodingKeys: String, CodingKey {
        case lane, account_id, thread_id, message_id, message_ids, counterparty_email
        case counterparty_name, subject, reason, since, age_seconds, usual_seconds
        case usual_samples, overdue, unread, starred, commitment_id, back_at
    }

    public init(
        lane: String,
        account_id: String,
        thread_id: String,
        message_id: String,
        message_ids: [String],
        counterparty_email: String,
        counterparty_name: String?,
        subject: String,
        reason: String,
        since: Date,
        age_seconds: Int64,
        usual_seconds: Int64? = nil,
        usual_samples: UInt32 = 0,
        overdue: Bool = false,
        unread: Bool = true,
        starred: Bool = false,
        commitment_id: String? = nil,
        back_at: Date? = nil
    ) {
        self.lane = lane
        self.account_id = account_id
        self.thread_id = thread_id
        self.message_id = message_id
        self.message_ids = message_ids
        self.counterparty_email = counterparty_email
        self.counterparty_name = counterparty_name
        self.subject = subject
        self.reason = reason
        self.since = since
        self.age_seconds = age_seconds
        self.usual_seconds = usual_seconds
        self.usual_samples = usual_samples
        self.overdue = overdue
        self.unread = unread
        self.starred = starred
        self.commitment_id = commitment_id
        self.back_at = back_at
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        lane = try c.decodeIfPresent(String.self, forKey: .lane) ?? "owed"
        account_id = try c.decode(String.self, forKey: .account_id)
        thread_id = try c.decode(String.self, forKey: .thread_id)
        message_id = try c.decode(String.self, forKey: .message_id)
        message_ids = try c.decodeIfPresent([String].self, forKey: .message_ids) ?? []
        counterparty_email = try c.decode(String.self, forKey: .counterparty_email)
        counterparty_name = try c.decodeIfPresent(String.self, forKey: .counterparty_name)
        subject = try c.decodeIfPresent(String.self, forKey: .subject) ?? ""
        reason = try c.decodeIfPresent(String.self, forKey: .reason) ?? ""
        since = try c.decodeIfPresent(Date.self, forKey: .since) ?? .now
        age_seconds = try c.decodeIfPresent(Int64.self, forKey: .age_seconds) ?? 0
        usual_seconds = try c.decodeIfPresent(Int64.self, forKey: .usual_seconds)
        usual_samples = try c.decodeIfPresent(UInt32.self, forKey: .usual_samples) ?? 0
        overdue = try c.decodeIfPresent(Bool.self, forKey: .overdue) ?? false
        unread = try c.decodeIfPresent(Bool.self, forKey: .unread) ?? false
        starred = try c.decodeIfPresent(Bool.self, forKey: .starred) ?? false
        commitment_id = try c.decodeIfPresent(String.self, forKey: .commitment_id)
        back_at = try c.decodeIfPresent(Date.self, forKey: .back_at)
    }

    public var displayName: String {
        if let n = counterparty_name, !n.isEmpty { return n }
        return counterparty_email
    }
}

public struct MxrScreenerQuestion: Codable, Sendable {
    public let account_id: String
    public let sender_email: String
    public let question: String
    public let choices: [MxrScreenerChoice]
}

public struct MxrScreenerChoice: Codable, Sendable {
    public let kind: String
    public let label: String
}

public struct MxrNowData: Codable, Sendable {
    public let generated_at: Date
    public let header: String
    public let headline: String
    public let people: MxrNowPeopleData
    public let due_soon: MxrNowDueData
    public let updates: MxrNowUpdatesCard?
    public let reading: MxrNowReadingPick?
    public let not_now: String?
    public let item_count: UInt32
    public let empty_state: String?
    public let next_at: Date?
    public let coming_up: [MxrRecordMoment]
    public let breakthroughs: [MxrNowBreakthrough]
    public let breakthrough_total: UInt32
    public let unaccounted: MxrUnaccountedInbox?

    enum CodingKeys: String, CodingKey {
        case generated_at, header, headline, people, due_soon, updates, reading
        case not_now, item_count, empty_state, next_at, coming_up, breakthroughs, breakthrough_total, unaccounted
    }

    public init(
        generated_at: Date = .now,
        header: String = "",
        headline: String = "",
        people: MxrNowPeopleData = MxrNowPeopleData(),
        due_soon: MxrNowDueData = MxrNowDueData(),
        updates: MxrNowUpdatesCard? = nil,
        reading: MxrNowReadingPick? = nil,
        not_now: String? = nil,
        item_count: UInt32 = 0,
        empty_state: String? = nil,
        next_at: Date? = nil,
        coming_up: [MxrRecordMoment] = [],
        breakthroughs: [MxrNowBreakthrough] = [],
        breakthrough_total: UInt32 = 0,
        unaccounted: MxrUnaccountedInbox? = nil
    ) {
        self.generated_at = generated_at
        self.header = header
        self.headline = headline
        self.people = people
        self.due_soon = due_soon
        self.updates = updates
        self.reading = reading
        self.not_now = not_now
        self.item_count = item_count
        self.empty_state = empty_state
        self.next_at = next_at
        self.coming_up = coming_up
        self.breakthroughs = breakthroughs
        self.breakthrough_total = max(breakthrough_total, UInt32(breakthroughs.count))
        self.unaccounted = unaccounted
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        generated_at = try c.decodeIfPresent(Date.self, forKey: .generated_at) ?? .now
        header = try c.decodeIfPresent(String.self, forKey: .header) ?? ""
        headline = try c.decodeIfPresent(String.self, forKey: .headline) ?? ""
        people = try c.decodeIfPresent(MxrNowPeopleData.self, forKey: .people) ?? MxrNowPeopleData()
        due_soon = try c.decodeIfPresent(MxrNowDueData.self, forKey: .due_soon) ?? MxrNowDueData()
        updates = try c.decodeIfPresent(MxrNowUpdatesCard.self, forKey: .updates)
        reading = try c.decodeIfPresent(MxrNowReadingPick.self, forKey: .reading)
        not_now = try c.decodeIfPresent(String.self, forKey: .not_now)
        item_count = try c.decodeIfPresent(UInt32.self, forKey: .item_count) ?? 0
        empty_state = try c.decodeIfPresent(String.self, forKey: .empty_state)
        next_at = try c.decodeIfPresent(Date.self, forKey: .next_at)
        coming_up = try c.decodeIfPresent([MxrRecordMoment].self, forKey: .coming_up) ?? []
        breakthroughs = try c.decodeIfPresent([MxrNowBreakthrough].self, forKey: .breakthroughs) ?? []
        breakthrough_total = try c.decodeIfPresent(UInt32.self, forKey: .breakthrough_total) ?? UInt32(breakthroughs.count)
        unaccounted = try c.decodeIfPresent(MxrUnaccountedInbox.self, forKey: .unaccounted)
    }
}

public struct MxrNowBreakthrough: Codable, Sendable, Identifiable {
    public var id: String { message_id }
    public let account_id: String
    public let message_id: String
    public let thread_id: String
    public let sender_email: String
    public let sender_name: String?
    public let subject: String
    public let date: Date
    public let home: String
    public let level: String
    public let why: String
    public let source: String
    public let model: String?
    public let unread: Bool

    enum CodingKeys: String, CodingKey {
        case account_id, message_id, thread_id, sender_email, sender_name, subject, date
        case home, level, why, source, model, unread
    }

    public init(
        account_id: String,
        message_id: String,
        thread_id: String,
        sender_email: String,
        sender_name: String? = nil,
        subject: String,
        date: Date = .now,
        home: String = "updates",
        level: String = "important",
        why: String,
        source: String = "model",
        model: String? = nil,
        unread: Bool = true
    ) {
        self.account_id = account_id
        self.message_id = message_id
        self.thread_id = thread_id
        self.sender_email = sender_email
        self.sender_name = sender_name
        self.subject = subject
        self.date = date
        self.home = home
        self.level = level
        self.why = why
        self.source = source
        self.model = model
        self.unread = unread
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decodeIfPresent(String.self, forKey: .account_id) ?? ""
        message_id = try c.decodeIfPresent(String.self, forKey: .message_id) ?? UUID().uuidString
        thread_id = try c.decodeIfPresent(String.self, forKey: .thread_id) ?? ""
        sender_email = try c.decodeIfPresent(String.self, forKey: .sender_email) ?? ""
        sender_name = try c.decodeIfPresent(String.self, forKey: .sender_name)
        subject = try c.decodeIfPresent(String.self, forKey: .subject) ?? ""
        date = try c.decodeIfPresent(Date.self, forKey: .date) ?? .now
        home = try c.decodeIfPresent(String.self, forKey: .home) ?? "updates"
        level = try c.decodeIfPresent(String.self, forKey: .level) ?? "important"
        why = try c.decodeIfPresent(String.self, forKey: .why) ?? ""
        source = try c.decodeIfPresent(String.self, forKey: .source) ?? "rule"
        model = try c.decodeIfPresent(String.self, forKey: .model)
        unread = try c.decodeIfPresent(Bool.self, forKey: .unread) ?? true
    }
}

public struct MxrUnaccountedInbox: Codable, Sendable {
    public let unread_count: UInt32
    public let inbox_unread_total: UInt32
    public let sample_senders: [String]
    public let sample_subjects: [String]

    enum CodingKeys: String, CodingKey {
        case unread_count, inbox_unread_total, sample_senders, sample_subjects
    }

    public init(
        unread_count: UInt32 = 0,
        inbox_unread_total: UInt32 = 0,
        sample_senders: [String] = [],
        sample_subjects: [String] = []
    ) {
        self.unread_count = unread_count
        self.inbox_unread_total = inbox_unread_total
        self.sample_senders = sample_senders
        self.sample_subjects = sample_subjects
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        unread_count = try c.decodeIfPresent(UInt32.self, forKey: .unread_count) ?? 0
        inbox_unread_total = try c.decodeIfPresent(UInt32.self, forKey: .inbox_unread_total) ?? 0
        sample_senders = try c.decodeIfPresent([String].self, forKey: .sample_senders) ?? []
        sample_subjects = try c.decodeIfPresent([String].self, forKey: .sample_subjects) ?? []
    }
}

public struct MxrNowPeopleData: Codable, Sendable {
    public let rows: [MxrNowPersonItem]
    public let total: UInt32
    public let split: MxrPeopleSplit
    public let more_line: String?
    public let overload_line: String?

    public init(
        rows: [MxrNowPersonItem] = [],
        total: UInt32 = 0,
        split: MxrPeopleSplit = MxrPeopleSplit(),
        more_line: String? = nil,
        overload_line: String? = nil
    ) {
        self.rows = rows
        self.total = total
        self.split = split
        self.more_line = more_line
        self.overload_line = overload_line
    }
}

public struct MxrNowPersonItem: Codable, Sendable, Identifiable {
    public var id: String { row.thread_id }
    public let row: MxrDeskRow
    public let why: String
    public let new_sender: MxrScreenerQuestion?

    public init(row: MxrDeskRow, why: String, new_sender: MxrScreenerQuestion? = nil) {
        self.row = row
        self.why = why
        self.new_sender = new_sender
    }
}

public struct MxrNowDueData: Codable, Sendable {
    public let todos: [MxrNowTodoItem]
    public let total: UInt32
    public let more_line: String?

    public init(todos: [MxrNowTodoItem] = [], total: UInt32 = 0, more_line: String? = nil) {
        self.todos = todos
        self.total = total
        self.more_line = more_line
    }
}

public struct MxrNowTodoItem: Codable, Sendable, Identifiable {
    public var id: String { todo.id }
    public let todo: MxrTodoItem
    public let why: String

    public init(todo: MxrTodoItem, why: String) {
        self.todo = todo
        self.why = why
    }
}

public struct MxrNowUpdatesCard: Codable, Sendable {
    public let message_count: UInt32
    public let source_count: UInt32
    public let line: String
    public let since: Date
    public let thread_ids: [String]
    public let title: String
    public let cut_label: String
    public let headline: String
    public let lines: [MxrUpdateLine]
    public let more_line: String?
    public let selection_token: String
    public let let_go_line: String?

    enum CodingKeys: String, CodingKey {
        case message_count, source_count, line, since, thread_ids, title, cut_label
        case headline, lines, more_line, selection_token, let_go_line
    }

    public init(
        message_count: UInt32,
        source_count: UInt32,
        line: String,
        since: Date,
        thread_ids: [String],
        title: String,
        cut_label: String,
        headline: String,
        lines: [MxrUpdateLine],
        more_line: String? = nil,
        selection_token: String = "",
        let_go_line: String? = nil
    ) {
        self.message_count = message_count
        self.source_count = source_count
        self.line = line
        self.since = since
        self.thread_ids = thread_ids
        self.title = title
        self.cut_label = cut_label
        self.headline = headline
        self.lines = lines
        self.more_line = more_line
        self.selection_token = selection_token
        self.let_go_line = let_go_line
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        message_count = try c.decodeIfPresent(UInt32.self, forKey: .message_count) ?? 0
        source_count = try c.decodeIfPresent(UInt32.self, forKey: .source_count) ?? 0
        line = try c.decodeIfPresent(String.self, forKey: .line) ?? ""
        since = try c.decodeIfPresent(Date.self, forKey: .since) ?? .now
        thread_ids = try c.decodeIfPresent([String].self, forKey: .thread_ids) ?? []
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? "Updates"
        cut_label = try c.decodeIfPresent(String.self, forKey: .cut_label) ?? ""
        headline = try c.decodeIfPresent(String.self, forKey: .headline) ?? ""
        lines = try c.decodeIfPresent([MxrUpdateLine].self, forKey: .lines) ?? []
        more_line = try c.decodeIfPresent(String.self, forKey: .more_line)
        selection_token = try c.decodeIfPresent(String.self, forKey: .selection_token) ?? ""
        let_go_line = try c.decodeIfPresent(String.self, forKey: .let_go_line)
    }
}

public struct MxrNowReadingPick: Codable, Sendable {
    public let account_id: String
    public let message_id: String
    public let thread_id: String
    public let sender_email: String
    public let sender_name: String?
    public let subject: String
    public let date: Date
    public let why: String

    public init(
        account_id: String,
        message_id: String,
        thread_id: String,
        sender_email: String,
        sender_name: String?,
        subject: String,
        date: Date,
        why: String
    ) {
        self.account_id = account_id
        self.message_id = message_id
        self.thread_id = thread_id
        self.sender_email = sender_email
        self.sender_name = sender_name
        self.subject = subject
        self.date = date
        self.why = why
    }
}

public struct MxrCodesEnvelope: Codable, Sendable {
    public let kind: String?
    public let codes: [MxrOneTimeCode]
}

public struct MxrOneTimeCode: Codable, Sendable, Identifiable {
    public var id: String { "\(message_id):\(code)" }
    public let code: String
    public let current: Bool
    public let expires_at: Date
    public let received_at: Date
    public let sender_name: String
    public let sender_host: String
    public let sender_email: String
    public let subject: String
    public let account_id: String
    public let message_id: String
    public let thread_id: String

    public init(
        code: String,
        current: Bool,
        expires_at: Date,
        received_at: Date,
        sender_name: String,
        sender_host: String,
        sender_email: String,
        subject: String,
        account_id: String,
        message_id: String,
        thread_id: String
    ) {
        self.code = code
        self.current = current
        self.expires_at = expires_at
        self.received_at = received_at
        self.sender_name = sender_name
        self.sender_host = sender_host
        self.sender_email = sender_email
        self.subject = subject
        self.account_id = account_id
        self.message_id = message_id
        self.thread_id = thread_id
    }

    public var formattedCode: String {
        let digits = code.replacingOccurrences(of: " ", with: "")
        if digits.count == 6 {
            return "\(digits.prefix(3)) \(digits.suffix(3))"
        }
        return code
    }
}

public struct MxrMessagesEnvelope: Codable, Sendable {
    public let kind: String?
    public let messages: MxrMessagesData
}

public struct MxrMessagesData: Codable, Sendable {
    public let generated_at: Date
    public let header: String
    public let your_turn: [MxrMessagesRow]
    public let your_turn_split: MxrPeopleSplit
    public let pinned: [MxrMessagesRow]
    public let recent: [MxrMessagesRow]
    public let quiet: [MxrMessagesRow]
    public let recent_total: UInt32
    public let quiet_total: UInt32
    public let matched: UInt32
    public let row_count: UInt32
    public let thread_count: UInt32
    public let empty_state: String?
    public let merge_suggestion_count: UInt32

    enum CodingKeys: String, CodingKey {
        case generated_at, header, your_turn, your_turn_split, pinned, recent, quiet
        case recent_total, quiet_total, matched, row_count, thread_count, empty_state
        case merge_suggestion_count
    }

    public init(
        generated_at: Date = .now,
        header: String = "",
        your_turn: [MxrMessagesRow] = [],
        your_turn_split: MxrPeopleSplit = MxrPeopleSplit(),
        pinned: [MxrMessagesRow] = [],
        recent: [MxrMessagesRow] = [],
        quiet: [MxrMessagesRow] = [],
        recent_total: UInt32 = 0,
        quiet_total: UInt32 = 0,
        matched: UInt32 = 0,
        row_count: UInt32 = 0,
        thread_count: UInt32 = 0,
        empty_state: String? = nil,
        merge_suggestion_count: UInt32 = 0
    ) {
        self.generated_at = generated_at
        self.header = header
        self.your_turn = your_turn
        self.your_turn_split = your_turn_split
        self.pinned = pinned
        self.recent = recent
        self.quiet = quiet
        self.recent_total = recent_total
        self.quiet_total = quiet_total
        self.matched = matched
        self.row_count = row_count
        self.thread_count = thread_count
        self.empty_state = empty_state
        self.merge_suggestion_count = merge_suggestion_count
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        generated_at = try c.decodeIfPresent(Date.self, forKey: .generated_at) ?? .now
        header = try c.decodeIfPresent(String.self, forKey: .header) ?? ""
        your_turn = try c.decodeIfPresent([MxrMessagesRow].self, forKey: .your_turn) ?? []
        your_turn_split = try c.decodeIfPresent(MxrPeopleSplit.self, forKey: .your_turn_split) ?? MxrPeopleSplit()
        pinned = try c.decodeIfPresent([MxrMessagesRow].self, forKey: .pinned) ?? []
        recent = try c.decodeIfPresent([MxrMessagesRow].self, forKey: .recent) ?? []
        quiet = try c.decodeIfPresent([MxrMessagesRow].self, forKey: .quiet) ?? []
        recent_total = try c.decodeIfPresent(UInt32.self, forKey: .recent_total) ?? 0
        quiet_total = try c.decodeIfPresent(UInt32.self, forKey: .quiet_total) ?? 0
        matched = try c.decodeIfPresent(UInt32.self, forKey: .matched) ?? 0
        row_count = try c.decodeIfPresent(UInt32.self, forKey: .row_count) ?? 0
        thread_count = try c.decodeIfPresent(UInt32.self, forKey: .thread_count) ?? 0
        empty_state = try c.decodeIfPresent(String.self, forKey: .empty_state)
        merge_suggestion_count = try c.decodeIfPresent(UInt32.self, forKey: .merge_suggestion_count) ?? 0
    }
}

public struct MxrMessagesRow: Codable, Sendable, Identifiable {
    public let id: String
    public let kind: String
    public let account_id: String
    public let band: String
    public let title: String
    public let person: MxrPersonRef?
    public let members: [MxrPersonRef]
    public let closeness: String
    public let your_turn: Bool
    public let last_at: Date
    public let turn_since: Date?
    public let preview: MxrMessagesPreview?
    public let draft: MxrMessagesRowDraft?
    public let topics: [MxrMessagesTopic]
    public let pace_label: String?
    public let overdue: Bool
    public let pinned: Bool
    public let unread: Bool
    public let why: String

    enum CodingKeys: String, CodingKey {
        case id, kind, account_id, band, title, person, members, closeness
        case your_turn, last_at, turn_since, preview, draft, topics, pace_label
        case overdue, pinned, unread, why
    }

    public init(
        id: String,
        kind: String = "person",
        account_id: String,
        band: String,
        title: String,
        person: MxrPersonRef?,
        members: [MxrPersonRef] = [],
        closeness: String = "regular",
        your_turn: Bool,
        last_at: Date,
        turn_since: Date? = nil,
        preview: MxrMessagesPreview?,
        draft: MxrMessagesRowDraft? = nil,
        topics: [MxrMessagesTopic],
        pace_label: String? = nil,
        overdue: Bool = false,
        pinned: Bool = false,
        unread: Bool = true,
        why: String = ""
    ) {
        self.id = id
        self.kind = kind
        self.account_id = account_id
        self.band = band
        self.title = title
        self.person = person
        self.members = members
        self.closeness = closeness
        self.your_turn = your_turn
        self.last_at = last_at
        self.turn_since = turn_since
        self.preview = preview
        self.draft = draft
        self.topics = topics
        self.pace_label = pace_label
        self.overdue = overdue
        self.pinned = pinned
        self.unread = unread
        self.why = why
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "person"
        account_id = try c.decode(String.self, forKey: .account_id)
        band = try c.decodeIfPresent(String.self, forKey: .band) ?? "recent"
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        person = try c.decodeIfPresent(MxrPersonRef.self, forKey: .person)
        members = try c.decodeIfPresent([MxrPersonRef].self, forKey: .members) ?? []
        closeness = try c.decodeIfPresent(String.self, forKey: .closeness) ?? "regular"
        your_turn = try c.decodeIfPresent(Bool.self, forKey: .your_turn) ?? false
        last_at = try c.decodeIfPresent(Date.self, forKey: .last_at) ?? .now
        turn_since = try c.decodeIfPresent(Date.self, forKey: .turn_since)
        preview = try c.decodeIfPresent(MxrMessagesPreview.self, forKey: .preview)
        draft = try c.decodeIfPresent(MxrMessagesRowDraft.self, forKey: .draft)
        topics = try c.decodeIfPresent([MxrMessagesTopic].self, forKey: .topics) ?? []
        pace_label = try c.decodeIfPresent(String.self, forKey: .pace_label)
        overdue = try c.decodeIfPresent(Bool.self, forKey: .overdue) ?? false
        pinned = try c.decodeIfPresent(Bool.self, forKey: .pinned) ?? false
        unread = try c.decodeIfPresent(Bool.self, forKey: .unread) ?? false
        why = try c.decodeIfPresent(String.self, forKey: .why) ?? ""
    }

    public var primaryEmail: String {
        person?.addresses.first ?? members.first?.addresses.first ?? id.replacingOccurrences(of: "person:", with: "")
    }

    public var primaryThreadID: String? {
        topics.first?.thread_id
    }
}

public struct MxrPersonRef: Codable, Sendable, Identifiable {
    public let id: String
    public let name: String?
    public let addresses: [String]

    public init(id: String, name: String?, addresses: [String]) {
        self.id = id
        self.name = name
        self.addresses = addresses
    }
}

public struct MxrMessagesPreview: Codable, Sendable {
    public let kind: String
    public let text: String
    public let message_id: String?
    public let model: String?

    public init(kind: String, text: String, message_id: String? = nil, model: String? = nil) {
        self.kind = kind
        self.text = text
        self.message_id = message_id
        self.model = model
    }
}

public struct MxrMessagesRowDraft: Codable, Sendable {
    public let draft_id: String
    public let thread_id: String
    public let text: String
    public let reply_all: Bool
    public let updated_at: Date
}

public struct MxrMessagesTopic: Codable, Sendable, Identifiable {
    public var id: String { thread_id }
    public let account_id: String
    public let thread_id: String
    public let subject: String
    public let shape: String
    public let state: String
    public let last_at: Date
    public let message_count: UInt32
    public let with: [String]
    public let message_ids: [String]
    public let reply_to_message_id: String

    enum CodingKeys: String, CodingKey {
        case account_id, thread_id, subject, shape, state, last_at, message_count
        case with, message_ids, reply_to_message_id
    }

    public init(
        account_id: String,
        thread_id: String,
        subject: String,
        shape: String = "one_to_one",
        state: String = "your_turn",
        last_at: Date,
        message_count: UInt32 = 1,
        with: [String] = [],
        message_ids: [String] = [],
        reply_to_message_id: String
    ) {
        self.account_id = account_id
        self.thread_id = thread_id
        self.subject = subject
        self.shape = shape
        self.state = state
        self.last_at = last_at
        self.message_count = message_count
        self.with = with
        self.message_ids = message_ids
        self.reply_to_message_id = reply_to_message_id
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decode(String.self, forKey: .account_id)
        thread_id = try c.decode(String.self, forKey: .thread_id)
        subject = try c.decodeIfPresent(String.self, forKey: .subject) ?? ""
        shape = try c.decodeIfPresent(String.self, forKey: .shape) ?? "one_to_one"
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "quiet"
        last_at = try c.decodeIfPresent(Date.self, forKey: .last_at) ?? .now
        message_count = try c.decodeIfPresent(UInt32.self, forKey: .message_count) ?? 1
        with = try c.decodeIfPresent([String].self, forKey: .with) ?? []
        message_ids = try c.decodeIfPresent([String].self, forKey: .message_ids) ?? []
        reply_to_message_id = try c.decodeIfPresent(String.self, forKey: .reply_to_message_id) ?? ""
    }
}

public struct MxrPersonPageEnvelope: Codable, Sendable {
    public let kind: String?
    public let page: MxrPersonPageData
}

public struct MxrPersonPageData: Codable, Sendable {
    public let row: MxrMessagesRow
    public let relationship_line: String
    public let header_line: String
    public let topics: [MxrMessagesTopic]
    public let conversation: MxrConversationData?

    enum CodingKeys: String, CodingKey {
        case row, relationship_line, header_line, topics, conversation
    }

    public init(
        row: MxrMessagesRow,
        relationship_line: String,
        header_line: String,
        topics: [MxrMessagesTopic],
        conversation: MxrConversationData?
    ) {
        self.row = row
        self.relationship_line = relationship_line
        self.header_line = header_line
        self.topics = topics
        self.conversation = conversation
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        row = try c.decode(MxrMessagesRow.self, forKey: .row)
        relationship_line = try c.decodeIfPresent(String.self, forKey: .relationship_line) ?? ""
        header_line = try c.decodeIfPresent(String.self, forKey: .header_line) ?? ""
        topics = try c.decodeIfPresent([MxrMessagesTopic].self, forKey: .topics) ?? []
        conversation = try c.decodeIfPresent(MxrConversationData.self, forKey: .conversation)
    }
}

public struct MxrConversationData: Codable, Sendable {
    public let account_id: String
    public let thread_id: String
    public let subject: String
    public let shape: String
    public let state: String
    public let messages: [MxrConversationMessage]
    public let earlier_count: UInt32
    public let composer: MxrComposerHint
}

public struct MxrConversationMessage: Codable, Sendable, Identifiable {
    public var id: String { message_id }
    public let message_id: String
    public let from: MxrAddress
    public let from_me: Bool
    public let date: Date
    public let text: String
    public let has_preserved_context: Bool
    public let trimmed_label: String?
    public let layout: String
    public let attachments: [MxrConversationAttachment]
    public let ask_quote: String?

    enum CodingKeys: String, CodingKey {
        case message_id, from, from_me, date, text, has_preserved_context
        case trimmed_label, layout, attachments, ask_quote
    }

    public init(
        message_id: String,
        from: MxrAddress,
        from_me: Bool,
        date: Date,
        text: String,
        has_preserved_context: Bool = false,
        trimmed_label: String? = nil,
        layout: String = "compact",
        attachments: [MxrConversationAttachment] = [],
        ask_quote: String? = nil
    ) {
        self.message_id = message_id
        self.from = from
        self.from_me = from_me
        self.date = date
        self.text = text
        self.has_preserved_context = has_preserved_context
        self.trimmed_label = trimmed_label
        self.layout = layout
        self.attachments = attachments
        self.ask_quote = ask_quote
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        message_id = try c.decode(String.self, forKey: .message_id)
        from = try c.decode(MxrAddress.self, forKey: .from)
        from_me = try c.decodeIfPresent(Bool.self, forKey: .from_me) ?? false
        date = try c.decodeIfPresent(Date.self, forKey: .date) ?? .now
        text = try c.decodeIfPresent(String.self, forKey: .text) ?? ""
        has_preserved_context = try c.decodeIfPresent(Bool.self, forKey: .has_preserved_context) ?? false
        trimmed_label = try c.decodeIfPresent(String.self, forKey: .trimmed_label)
        layout = try c.decodeIfPresent(String.self, forKey: .layout) ?? "compact"
        attachments = try c.decodeIfPresent([MxrConversationAttachment].self, forKey: .attachments) ?? []
        ask_quote = try c.decodeIfPresent(String.self, forKey: .ask_quote)
    }
}

public struct MxrConversationAttachment: Codable, Sendable, Identifiable {
    public var id: String { attachment_id }
    public let attachment_id: String
    public let filename: String
    public let size_bytes: UInt64
}

public struct MxrComposerHint: Codable, Sendable {
    public let label: String
    public let reply_to_message_id: String
    public let reply_all: Bool
}

public struct MxrAckEnvelope: Codable, Sendable {
    public let kind: String?
    public let ack: MxrAckPlan
}

public struct MxrAckPlan: Codable, Sendable {
    public let account_id: String
    public let thread_id: String
    public let reply_to_message_id: String
    public let from: String
    public let to: [MxrAddress]
    public let subject: String
    public let text: String
    public let countdown_seconds: UInt32
    public let dry_run: Bool
    public let preview_token: String?
    public let sent_message_id: String?
}

public struct MxrTodoRunwayEnvelope: Codable, Sendable {
    public let kind: String?
    public let runway: MxrTodoRunwayData
}

public struct MxrTodoRunwayData: Codable, Sendable {
    public let generated_at: Date
    public let header: String
    public let headline: String
    public let empty_state: String?
    public let now: [MxrTodoItem]
    public let coming_up: [MxrTodoWeek]
    public let later: [MxrTodoItem]
    public let whenever: [MxrTodoItem]
    public let done_this_week: [MxrTodoItem]
    public let catchup_count: UInt32
    public let expired_since_last_looked: UInt32

    enum CodingKeys: String, CodingKey {
        case generated_at, header, headline, empty_state, now, coming_up, later
        case whenever, done_this_week, catchup_count, expired_since_last_looked
    }

    public init(
        generated_at: Date = .now,
        header: String = "",
        headline: String = "",
        empty_state: String? = nil,
        now: [MxrTodoItem] = [],
        coming_up: [MxrTodoWeek] = [],
        later: [MxrTodoItem] = [],
        whenever: [MxrTodoItem] = [],
        done_this_week: [MxrTodoItem] = [],
        catchup_count: UInt32 = 0,
        expired_since_last_looked: UInt32 = 0
    ) {
        self.generated_at = generated_at
        self.header = header
        self.headline = headline
        self.empty_state = empty_state
        self.now = now
        self.coming_up = coming_up
        self.later = later
        self.whenever = whenever
        self.done_this_week = done_this_week
        self.catchup_count = catchup_count
        self.expired_since_last_looked = expired_since_last_looked
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        generated_at = try c.decodeIfPresent(Date.self, forKey: .generated_at) ?? .now
        header = try c.decodeIfPresent(String.self, forKey: .header) ?? ""
        headline = try c.decodeIfPresent(String.self, forKey: .headline) ?? ""
        empty_state = try c.decodeIfPresent(String.self, forKey: .empty_state)
        now = try c.decodeIfPresent([MxrTodoItem].self, forKey: .now) ?? []
        coming_up = try c.decodeIfPresent([MxrTodoWeek].self, forKey: .coming_up) ?? []
        later = try c.decodeIfPresent([MxrTodoItem].self, forKey: .later) ?? []
        whenever = try c.decodeIfPresent([MxrTodoItem].self, forKey: .whenever) ?? []
        done_this_week = try c.decodeIfPresent([MxrTodoItem].self, forKey: .done_this_week) ?? []
        catchup_count = try c.decodeIfPresent(UInt32.self, forKey: .catchup_count) ?? 0
        expired_since_last_looked = try c.decodeIfPresent(UInt32.self, forKey: .expired_since_last_looked) ?? 0
    }
}

public struct MxrTodoWeek: Codable, Sendable, Identifiable {
    public var id: String { week_start }
    public let week_start: String
    public let label: String
    public let todos: [MxrTodoItem]

    public init(week_start: String, label: String, todos: [MxrTodoItem]) {
        self.week_start = week_start
        self.label = label
        self.todos = todos
    }
}

public struct MxrTodoItem: Codable, Sendable, Identifiable {
    public let id: String
    public let account_id: String
    public let kind: String
    public let verb: String
    public let title: String
    public let counterparty: String?
    public let person_label: String?
    public let amount: MxrAmount?
    public let due_at: Date?
    public let due_words: String?
    public let act_by_at: Date?
    public let scheduled_for: Date?
    public let state: String
    public let origin: String
    public let why: String
    public let next: String?
    public let when_label: String
    public let overdue: Bool
    public let thread_id: String?
    public let source_message_id: String?
    public let source_date: Date?
    public let unread: Bool?
    public let seen_revision: String?
    public let fields: [MxrTodoField]
    public let created_at: Date
    public let updated_at: Date

    enum CodingKeys: String, CodingKey {
        case id, account_id, kind, verb, title, counterparty, person_label, amount
        case due_at, due_words, act_by_at, scheduled_for, state, origin, why, next
        case when_label, overdue, thread_id, source_message_id, source_date
        case unread, seen_revision, fields, created_at, updated_at
    }

    public init(
        id: String,
        account_id: String,
        kind: String = "other",
        verb: String = "",
        title: String,
        counterparty: String? = nil,
        person_label: String? = nil,
        amount: MxrAmount? = nil,
        due_at: Date? = nil,
        due_words: String? = nil,
        act_by_at: Date? = nil,
        scheduled_for: Date? = nil,
        state: String = "open",
        origin: String = "rule",
        why: String = "",
        next: String? = nil,
        when_label: String = "",
        overdue: Bool = false,
        thread_id: String? = nil,
        source_message_id: String? = nil,
        source_date: Date? = nil,
        unread: Bool? = true,
        seen_revision: String? = nil,
        fields: [MxrTodoField] = [],
        created_at: Date = .now,
        updated_at: Date = .now
    ) {
        self.id = id
        self.account_id = account_id
        self.kind = kind
        self.verb = verb
        self.title = title
        self.counterparty = counterparty
        self.person_label = person_label
        self.amount = amount
        self.due_at = due_at
        self.due_words = due_words
        self.act_by_at = act_by_at
        self.scheduled_for = scheduled_for
        self.state = state
        self.origin = origin
        self.why = why
        self.next = next
        self.when_label = when_label
        self.overdue = overdue
        self.thread_id = thread_id
        self.source_message_id = source_message_id
        self.source_date = source_date
        self.unread = unread
        self.seen_revision = seen_revision
        self.fields = fields
        self.created_at = created_at
        self.updated_at = updated_at
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        account_id = try c.decode(String.self, forKey: .account_id)
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "other"
        verb = try c.decodeIfPresent(String.self, forKey: .verb) ?? ""
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        counterparty = try c.decodeIfPresent(String.self, forKey: .counterparty)
        person_label = try c.decodeIfPresent(String.self, forKey: .person_label)
        amount = try c.decodeIfPresent(MxrAmount.self, forKey: .amount)
        due_at = try c.decodeIfPresent(Date.self, forKey: .due_at)
        due_words = try c.decodeIfPresent(String.self, forKey: .due_words)
        act_by_at = try c.decodeIfPresent(Date.self, forKey: .act_by_at)
        scheduled_for = try c.decodeIfPresent(Date.self, forKey: .scheduled_for)
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "open"
        origin = try c.decodeIfPresent(String.self, forKey: .origin) ?? "rule"
        why = try c.decodeIfPresent(String.self, forKey: .why) ?? ""
        next = try c.decodeIfPresent(String.self, forKey: .next)
        when_label = try c.decodeIfPresent(String.self, forKey: .when_label) ?? ""
        overdue = try c.decodeIfPresent(Bool.self, forKey: .overdue) ?? false
        thread_id = try c.decodeIfPresent(String.self, forKey: .thread_id)
        source_message_id = try c.decodeIfPresent(String.self, forKey: .source_message_id)
        source_date = try c.decodeIfPresent(Date.self, forKey: .source_date)
        unread = try c.decodeIfPresent(Bool.self, forKey: .unread)
        seen_revision = try c.decodeIfPresent(String.self, forKey: .seen_revision)
        fields = try c.decodeIfPresent([MxrTodoField].self, forKey: .fields) ?? []
        created_at = try c.decodeIfPresent(Date.self, forKey: .created_at) ?? .now
        updated_at = try c.decodeIfPresent(Date.self, forKey: .updated_at) ?? .now
    }

    public var isDueToday: Bool {
        if overdue { return false }
        let target = act_by_at ?? due_at
        if let target {
            return Calendar.current.isDateInToday(target)
        }
        return when_label.lowercased().contains("today")
    }
}

public struct MxrAmount: Codable, Sendable, Equatable {
    public let minor: Int64
    public let currency: String
    public let display: String

    public init(minor: Int64, currency: String, display: String) {
        self.minor = minor
        self.currency = currency
        self.display = display
    }
}

public struct MxrTodoField: Codable, Sendable {
    public let field: String
    public let source: String
    public let checked: Bool
    public let evidence: String?
    public let source_label: String
}

public struct MxrTodoChangeEnvelope: Codable, Sendable {
    public let kind: String?
    public let change: MxrTodoChangeData
}

public struct MxrTodoChangeData: Codable, Sendable {
    public let correction_undo: String?
    public let dry_run: Bool
    public let action: String
    public let changed: [MxrTodoItem]
    public let summary: String

    enum CodingKeys: String, CodingKey {
        case correction_undo, dry_run, action, changed, summary
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        correction_undo = try c.decodeIfPresent(String.self, forKey: .correction_undo)
        dry_run = try c.decodeIfPresent(Bool.self, forKey: .dry_run) ?? false
        action = try c.decodeIfPresent(String.self, forKey: .action) ?? ""
        changed = try c.decodeIfPresent([MxrTodoItem].self, forKey: .changed) ?? []
        summary = try c.decodeIfPresent(String.self, forKey: .summary) ?? ""
    }
}

public struct MxrUpdatesEnvelope: Codable, Sendable {
    public let kind: String?
    public let digest: MxrUpdatesDigestData
}

public struct MxrUpdatesSince: Codable, Sendable {
    public let label: String
    public let message_count: UInt32
    public let source_count: UInt32
    public let lines: [MxrUpdateLine]

    enum CodingKeys: String, CodingKey {
        case label, message_count, source_count, lines
    }

    public init(
        label: String = "",
        message_count: UInt32 = 0,
        source_count: UInt32 = 0,
        lines: [MxrUpdateLine] = []
    ) {
        self.label = label
        self.message_count = message_count
        self.source_count = source_count
        self.lines = lines
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        message_count = try c.decodeIfPresent(UInt32.self, forKey: .message_count) ?? 0
        source_count = try c.decodeIfPresent(UInt32.self, forKey: .source_count) ?? 0
        lines = try c.decodeIfPresent([MxrUpdateLine].self, forKey: .lines) ?? []
    }
}

public struct MxrUpdatesDigestData: Codable, Sendable {
    public let generated_at: Date
    public let header: String
    public let cut: MxrUpdatesCut
    public let headline: String
    public let message_count: UInt32
    public let source_count: UInt32
    public let needs_a_look: [MxrUpdateLine]
    public let changed: [MxrUpdateLine]
    public let routine: [MxrUpdateLine]
    public let since: MxrUpdatesSince
    public let hidden_line: String?
    public let expired_line: String?
    public let expired_count: UInt32
    public let let_go_line: String?
    public let selection_token: String
    public let empty_state: String?

    enum CodingKeys: String, CodingKey {
        case generated_at, header, cut, headline, message_count, source_count
        case needs_a_look, changed, routine, since, hidden_line, expired_line, expired_count
        case let_go_line, selection_token, empty_state
    }

    public init(
        generated_at: Date = .now,
        header: String = "",
        cut: MxrUpdatesCut = MxrUpdatesCut(),
        headline: String = "",
        message_count: UInt32 = 0,
        source_count: UInt32 = 0,
        needs_a_look: [MxrUpdateLine] = [],
        changed: [MxrUpdateLine] = [],
        routine: [MxrUpdateLine] = [],
        since: MxrUpdatesSince = MxrUpdatesSince(),
        hidden_line: String? = nil,
        expired_line: String? = nil,
        expired_count: UInt32 = 0,
        let_go_line: String? = nil,
        selection_token: String = "",
        empty_state: String? = nil
    ) {
        self.generated_at = generated_at
        self.header = header
        self.cut = cut
        self.headline = headline
        self.message_count = message_count
        self.source_count = source_count
        self.needs_a_look = needs_a_look
        self.changed = changed
        self.routine = routine
        self.since = since
        self.hidden_line = hidden_line
        self.expired_line = expired_line
        self.expired_count = expired_count
        self.let_go_line = let_go_line
        self.selection_token = selection_token
        self.empty_state = empty_state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        generated_at = try c.decodeIfPresent(Date.self, forKey: .generated_at) ?? .now
        header = try c.decodeIfPresent(String.self, forKey: .header) ?? ""
        cut = try c.decodeIfPresent(MxrUpdatesCut.self, forKey: .cut) ?? MxrUpdatesCut()
        headline = try c.decodeIfPresent(String.self, forKey: .headline) ?? ""
        message_count = try c.decodeIfPresent(UInt32.self, forKey: .message_count) ?? 0
        source_count = try c.decodeIfPresent(UInt32.self, forKey: .source_count) ?? 0
        needs_a_look = try c.decodeIfPresent([MxrUpdateLine].self, forKey: .needs_a_look) ?? []
        changed = try c.decodeIfPresent([MxrUpdateLine].self, forKey: .changed) ?? []
        routine = try c.decodeIfPresent([MxrUpdateLine].self, forKey: .routine) ?? []
        since = try c.decodeIfPresent(MxrUpdatesSince.self, forKey: .since) ?? MxrUpdatesSince()
        hidden_line = try c.decodeIfPresent(String.self, forKey: .hidden_line)
        expired_line = try c.decodeIfPresent(String.self, forKey: .expired_line)
        expired_count = try c.decodeIfPresent(UInt32.self, forKey: .expired_count) ?? 0
        let_go_line = try c.decodeIfPresent(String.self, forKey: .let_go_line)
        selection_token = try c.decodeIfPresent(String.self, forKey: .selection_token) ?? ""
        empty_state = try c.decodeIfPresent(String.self, forKey: .empty_state)
    }
}

public struct MxrUpdatesCut: Codable, Sendable {
    public let at: Date
    public let label: String
    public let title: String
    public let next_label: String

    enum CodingKeys: String, CodingKey { case at, label, title, next_label }

    public init(at: Date = .now, label: String = "Today", title: String = "Digest", next_label: String = "08:30") {
        self.at = at
        self.label = label
        self.title = title
        self.next_label = next_label
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        at = try c.decodeIfPresent(Date.self, forKey: .at) ?? .now
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        next_label = try c.decodeIfPresent(String.self, forKey: .next_label) ?? ""
    }
}

public struct MxrUpdateLine: Codable, Sendable, Identifiable {
    public let id: String
    public let section: String
    public let account_id: String
    public let source_key: String
    public let source_name: String
    public let sender_email: String
    public let fact: String
    public let code: String?
    public let signal: String
    public let count: UInt32
    public let message_ids: [String]
    public let thread_ids: [String]
    public let latest_message_id: String?
    public let latest_thread_id: String?
    public let latest_at: Date
    public let time_label: String?
    public let unread: Bool?
    public let seen_revision: String?
    public let tracker: MxrUpdateTracker?
    public let why: String
    public let setting: String

    enum CodingKeys: String, CodingKey {
        case id, section, account_id, source_key, source_name, sender_email, fact
        case code, signal, count, message_ids, thread_ids, latest_message_id
        case latest_thread_id, latest_at, time_label, unread, seen_revision
        case tracker, why, setting
    }

    public init(
        id: String,
        section: String = "needs_a_look",
        account_id: String,
        source_key: String,
        source_name: String,
        sender_email: String = "",
        fact: String,
        code: String? = nil,
        signal: String = "changed",
        count: UInt32 = 1,
        message_ids: [String] = [],
        thread_ids: [String] = [],
        latest_message_id: String? = nil,
        latest_thread_id: String? = nil,
        latest_at: Date = .now,
        time_label: String? = nil,
        unread: Bool? = true,
        seen_revision: String? = nil,
        tracker: MxrUpdateTracker? = nil,
        why: String = "",
        setting: String = "every_digest"
    ) {
        self.id = id
        self.section = section
        self.account_id = account_id
        self.source_key = source_key
        self.source_name = source_name
        self.sender_email = sender_email
        self.fact = fact
        self.code = code
        self.signal = signal
        self.count = count
        self.message_ids = message_ids
        self.thread_ids = thread_ids
        self.latest_message_id = latest_message_id
        self.latest_thread_id = latest_thread_id
        self.latest_at = latest_at
        self.time_label = time_label
        self.unread = unread
        self.seen_revision = seen_revision
        self.tracker = tracker
        self.why = why
        self.setting = setting
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        section = try c.decodeIfPresent(String.self, forKey: .section) ?? "routine"
        account_id = try c.decode(String.self, forKey: .account_id)
        source_key = try c.decodeIfPresent(String.self, forKey: .source_key) ?? id
        source_name = try c.decodeIfPresent(String.self, forKey: .source_name) ?? ""
        sender_email = try c.decodeIfPresent(String.self, forKey: .sender_email) ?? ""
        fact = try c.decodeIfPresent(String.self, forKey: .fact) ?? ""
        code = try c.decodeIfPresent(String.self, forKey: .code)
        signal = try c.decodeIfPresent(String.self, forKey: .signal) ?? "routine"
        count = try c.decodeIfPresent(UInt32.self, forKey: .count) ?? 1
        message_ids = try c.decodeIfPresent([String].self, forKey: .message_ids) ?? []
        thread_ids = try c.decodeIfPresent([String].self, forKey: .thread_ids) ?? []
        latest_message_id = try c.decodeIfPresent(String.self, forKey: .latest_message_id)
        latest_thread_id = try c.decodeIfPresent(String.self, forKey: .latest_thread_id)
        latest_at = try c.decodeIfPresent(Date.self, forKey: .latest_at) ?? .now
        time_label = try c.decodeIfPresent(String.self, forKey: .time_label)
        unread = try c.decodeIfPresent(Bool.self, forKey: .unread)
        seen_revision = try c.decodeIfPresent(String.self, forKey: .seen_revision)
        tracker = try c.decodeIfPresent(MxrUpdateTracker.self, forKey: .tracker)
        why = try c.decodeIfPresent(String.self, forKey: .why) ?? ""
        setting = try c.decodeIfPresent(String.self, forKey: .setting) ?? "every_digest"
    }
}

public struct MxrUpdateTracker: Codable, Sendable {
    public let kind: String
    public let state: String
    public let state_label: String
    public let outcome: String
    public let detail: String?
    public let tracking_number: String?
    public let order_number: String?

    public init(
        kind: String,
        state: String,
        state_label: String,
        outcome: String,
        detail: String? = nil,
        tracking_number: String? = nil,
        order_number: String? = nil
    ) {
        self.kind = kind
        self.state = state
        self.state_label = state_label
        self.outcome = outcome
        self.detail = detail
        self.tracking_number = tracking_number
        self.order_number = order_number
    }
}

public struct MxrUpdatesLetGoEnvelope: Codable, Sendable {
    public let kind: String?
    public let result: MxrUpdatesLetGoData
}

public struct MxrUpdatesLetGoData: Codable, Sendable {
    public let dry_run: Bool
    public let cut_at: Date?
    public let line: String
    public let message_count: UInt32
    public let source_count: UInt32
    public let selection_token: String
    public let mutation_id: String?
}

public struct MxrReadingEnvelope: Codable, Sendable {
    public let kind: String?
    public let edition: MxrReadingEditionData
}

public struct MxrReadingEditionData: Codable, Sendable {
    public let generated_at: Date
    public let header: String
    public let bands: [MxrReadingBandGroup]
    public let later: [MxrReadingItem]
    public let later_count: UInt32
    public let pace_wpm: UInt32
    public let empty: MxrReadingEmpty?

    enum CodingKeys: String, CodingKey {
        case generated_at, header, bands, later, later_count, pace_wpm, empty
    }

    public init(
        generated_at: Date = .now,
        header: String = "",
        bands: [MxrReadingBandGroup] = [],
        later: [MxrReadingItem] = [],
        later_count: UInt32 = 0,
        pace_wpm: UInt32 = 240,
        empty: MxrReadingEmpty? = nil
    ) {
        self.generated_at = generated_at
        self.header = header
        self.bands = bands
        self.later = later
        self.later_count = later_count
        self.pace_wpm = pace_wpm
        self.empty = empty
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        generated_at = try c.decodeIfPresent(Date.self, forKey: .generated_at) ?? .now
        header = try c.decodeIfPresent(String.self, forKey: .header) ?? ""
        bands = try c.decodeIfPresent([MxrReadingBandGroup].self, forKey: .bands) ?? []
        later = try c.decodeIfPresent([MxrReadingItem].self, forKey: .later) ?? []
        later_count = try c.decodeIfPresent(UInt32.self, forKey: .later_count) ?? 0
        pace_wpm = try c.decodeIfPresent(UInt32.self, forKey: .pace_wpm) ?? 240
        empty = try c.decodeIfPresent(MxrReadingEmpty.self, forKey: .empty)
    }
}

public struct MxrReadingBandGroup: Codable, Sendable, Identifiable {
    public var id: String { band }
    public let band: String
    public let label: String
    public let note: String?
    public let items: [MxrReadingItem]

    public init(band: String, label: String, note: String? = nil, items: [MxrReadingItem]) {
        self.band = band
        self.label = label
        self.note = note
        self.items = items
    }
}

public struct MxrReadingEmpty: Codable, Sendable {
    public let never_had_any: Bool
    public let line: String
}

public struct MxrReadingMarginalia: Codable, Sendable, Equatable {
    public let article_id: String
    public let read_url: String
    public let sent_at: Date
    public let highlights_synced_at: Date?

    public init(
        article_id: String,
        read_url: String,
        sent_at: Date = .now,
        highlights_synced_at: Date? = nil
    ) {
        self.article_id = article_id
        self.read_url = read_url
        self.sent_at = sent_at
        self.highlights_synced_at = highlights_synced_at
    }
}

public struct MxrReadingItem: Codable, Sendable, Identifiable {
    public var id: String { item_key }
    public let item_key: String
    public let account_id: String
    public let message_id: String
    public let thread_id: String
    public let kind: String
    public let shape: String
    public let title: String
    public let standfirst: String?
    public let source: String
    public let sender_email: String
    public let words: UInt32
    public let minutes: UInt32
    public let url: String?
    public let domain: String?
    public let arrived_at: Date
    public let why: String
    public let fades: String?
    public let on_later: Bool
    public let progress: Double
    public let opened: Bool
    public let finished: Bool
    public let marginalia: MxrReadingMarginalia?

    enum CodingKeys: String, CodingKey {
        case item_key, account_id, message_id, thread_id, kind, shape, title, standfirst
        case source, sender_email, words, minutes, url, domain, arrived_at, why, fades
        case on_later, progress, opened, finished, marginalia
    }

    public init(
        item_key: String,
        account_id: String,
        message_id: String,
        thread_id: String,
        kind: String = "issue",
        shape: String = "single",
        title: String,
        standfirst: String? = nil,
        source: String,
        sender_email: String,
        words: UInt32 = 1200,
        minutes: UInt32 = 5,
        url: String? = nil,
        domain: String? = nil,
        arrived_at: Date = .now,
        why: String = "",
        fades: String? = nil,
        on_later: Bool = false,
        progress: Double = 0,
        opened: Bool = false,
        finished: Bool = false,
        marginalia: MxrReadingMarginalia? = nil
    ) {
        self.item_key = item_key
        self.account_id = account_id
        self.message_id = message_id
        self.thread_id = thread_id
        self.kind = kind
        self.shape = shape
        self.title = title
        self.standfirst = standfirst
        self.source = source
        self.sender_email = sender_email
        self.words = words
        self.minutes = minutes
        self.url = url
        self.domain = domain
        self.arrived_at = arrived_at
        self.why = why
        self.fades = fades
        self.on_later = on_later
        self.progress = progress
        self.opened = opened
        self.finished = finished
        self.marginalia = marginalia
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        item_key = try c.decode(String.self, forKey: .item_key)
        account_id = try c.decode(String.self, forKey: .account_id)
        message_id = try c.decode(String.self, forKey: .message_id)
        thread_id = try c.decode(String.self, forKey: .thread_id)
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "issue"
        shape = try c.decodeIfPresent(String.self, forKey: .shape) ?? "single"
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        standfirst = try c.decodeIfPresent(String.self, forKey: .standfirst)
        source = try c.decodeIfPresent(String.self, forKey: .source) ?? ""
        sender_email = try c.decodeIfPresent(String.self, forKey: .sender_email) ?? ""
        words = try c.decodeIfPresent(UInt32.self, forKey: .words) ?? 0
        minutes = try c.decodeIfPresent(UInt32.self, forKey: .minutes) ?? 1
        url = try c.decodeIfPresent(String.self, forKey: .url)
        domain = try c.decodeIfPresent(String.self, forKey: .domain)
        arrived_at = try c.decodeIfPresent(Date.self, forKey: .arrived_at) ?? .now
        why = try c.decodeIfPresent(String.self, forKey: .why) ?? ""
        fades = try c.decodeIfPresent(String.self, forKey: .fades)
        on_later = try c.decodeIfPresent(Bool.self, forKey: .on_later) ?? false
        progress = try c.decodeIfPresent(Double.self, forKey: .progress) ?? 0
        opened = try c.decodeIfPresent(Bool.self, forKey: .opened) ?? false
        finished = try c.decodeIfPresent(Bool.self, forKey: .finished) ?? false
        marginalia = try c.decodeIfPresent(MxrReadingMarginalia.self, forKey: .marginalia)
    }
}

public struct MxrReadingItemEnvelope: Codable, Sendable {
    public let kind: String?
    public let item: MxrReadingItemDetail
}

public struct MxrReadingItemDetail: Codable, Sendable {
    public let item: MxrReadingItem
    public let paragraphs: [MxrReadingParagraph]
    public let html: String?
    public let minutes_left: UInt32
    public let pace_wpm: UInt32

    enum CodingKeys: String, CodingKey {
        case item, paragraphs, html, minutes_left, pace_wpm
    }

    public init(
        item: MxrReadingItem,
        paragraphs: [MxrReadingParagraph],
        html: String? = nil,
        minutes_left: UInt32 = 4,
        pace_wpm: UInt32 = 240
    ) {
        self.item = item
        self.paragraphs = paragraphs
        self.html = html
        self.minutes_left = minutes_left
        self.pace_wpm = pace_wpm
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        item = try c.decode(MxrReadingItem.self, forKey: .item)
        paragraphs = try c.decodeIfPresent([MxrReadingParagraph].self, forKey: .paragraphs) ?? []
        html = try c.decodeIfPresent(String.self, forKey: .html)
        minutes_left = try c.decodeIfPresent(UInt32.self, forKey: .minutes_left) ?? item.minutes
        pace_wpm = try c.decodeIfPresent(UInt32.self, forKey: .pace_wpm) ?? 240
    }
}

public struct MxrReadingParagraph: Codable, Sendable, Identifiable {
    public var id: String { "\(kind)-\(text.prefix(40))" }
    public let kind: String
    public let text: String

    public init(kind: String, text: String) {
        self.kind = kind
        self.text = text
    }
}

public struct MxrRecordLedgerEnvelope: Codable, Sendable {
    public let kind: String?
    public let ledger: MxrRecordLedgerData
}

public struct MxrRecordLedgerData: Codable, Sendable {
    public let header: String
    public let total: UInt32
    public let matching: UInt32
    public let records: [MxrRecordItem]
    public let months: [MxrRecordMonth]
    public let coming_up: [MxrRecordMoment]
    public let empty_state: String?

    enum CodingKeys: String, CodingKey {
        case header, total, matching, records, months, coming_up, empty_state
    }

    public init(
        header: String = "",
        total: UInt32 = 0,
        matching: UInt32 = 0,
        records: [MxrRecordItem] = [],
        months: [MxrRecordMonth] = [],
        coming_up: [MxrRecordMoment] = [],
        empty_state: String? = nil
    ) {
        self.header = header
        self.total = total
        self.matching = matching
        self.records = records
        self.months = months
        self.coming_up = coming_up
        self.empty_state = empty_state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        header = try c.decodeIfPresent(String.self, forKey: .header) ?? ""
        total = try c.decodeIfPresent(UInt32.self, forKey: .total) ?? 0
        matching = try c.decodeIfPresent(UInt32.self, forKey: .matching) ?? 0
        records = try c.decodeIfPresent([MxrRecordItem].self, forKey: .records) ?? []
        months = try c.decodeIfPresent([MxrRecordMonth].self, forKey: .months) ?? []
        coming_up = try c.decodeIfPresent([MxrRecordMoment].self, forKey: .coming_up) ?? []
        empty_state = try c.decodeIfPresent(String.self, forKey: .empty_state)
    }
}

public struct MxrRecordMonth: Codable, Sendable, Identifiable {
    public var id: String { month }
    public let month: String
    public let label: String
    public let count: UInt32
    public let totals: [MxrAmount]

    public init(month: String, label: String, count: UInt32, totals: [MxrAmount]) {
        self.month = month
        self.label = label
        self.count = count
        self.totals = totals
    }
}

public struct MxrRecordMoment: Codable, Sendable, Identifiable {
    public var id: String { "\(record_id)-\(kind)" }
    public let kind: String
    public let record_id: String
    public let at: Date
    public let label: String
}

public struct MxrRecordEnvelope: Codable, Sendable {
    public let kind: String?
    public let record: MxrRecordItem
}

public struct MxrRecordItem: Codable, Sendable, Identifiable {
    public let id: String
    public let account_id: String
    public let kind: String
    public let kind_label: String
    public let issuer: String?
    public let title: String?
    public let reference: String?
    public let reference_label: String
    public let amount: MxrAmount?
    public let date: Date?
    public let checked: Bool
    public let stage_line: String?
    public let detail_line: String?
    public let why: String
    public let thread_id: String?
    public let message_id: String?
    public let fields: [MxrRecordField]

    enum CodingKeys: String, CodingKey {
        case id, account_id, kind, kind_label, issuer, title, reference, reference_label
        case amount, date, checked, stage_line, detail_line, why, thread_id, message_id, fields
    }

    public init(
        id: String,
        account_id: String,
        kind: String,
        kind_label: String,
        issuer: String?,
        title: String?,
        reference: String? = nil,
        reference_label: String = "Reference",
        amount: MxrAmount? = nil,
        date: Date? = nil,
        checked: Bool = true,
        stage_line: String? = nil,
        detail_line: String? = nil,
        why: String = "",
        thread_id: String? = nil,
        message_id: String? = nil,
        fields: [MxrRecordField] = []
    ) {
        self.id = id
        self.account_id = account_id
        self.kind = kind
        self.kind_label = kind_label
        self.issuer = issuer
        self.title = title
        self.reference = reference
        self.reference_label = reference_label
        self.amount = amount
        self.date = date
        self.checked = checked
        self.stage_line = stage_line
        self.detail_line = detail_line
        self.why = why
        self.thread_id = thread_id
        self.message_id = message_id
        self.fields = fields
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        account_id = try c.decode(String.self, forKey: .account_id)
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "receipt"
        kind_label = try c.decodeIfPresent(String.self, forKey: .kind_label) ?? "Receipt"
        issuer = try c.decodeIfPresent(String.self, forKey: .issuer)
        title = try c.decodeIfPresent(String.self, forKey: .title)
        reference = try c.decodeIfPresent(String.self, forKey: .reference)
        reference_label = try c.decodeIfPresent(String.self, forKey: .reference_label) ?? "Reference"
        amount = try c.decodeIfPresent(MxrAmount.self, forKey: .amount)
        date = try c.decodeIfPresent(Date.self, forKey: .date)
        checked = try c.decodeIfPresent(Bool.self, forKey: .checked) ?? false
        stage_line = try c.decodeIfPresent(String.self, forKey: .stage_line)
        detail_line = try c.decodeIfPresent(String.self, forKey: .detail_line)
        why = try c.decodeIfPresent(String.self, forKey: .why) ?? ""
        thread_id = try c.decodeIfPresent(String.self, forKey: .thread_id)
        message_id = try c.decodeIfPresent(String.self, forKey: .message_id)
        fields = try c.decodeIfPresent([MxrRecordField].self, forKey: .fields) ?? []
    }
}

public struct MxrRecordField: Codable, Sendable, Identifiable {
    public var id: String { field }
    public let field: String
    public let label: String
    public let value: String
    public let copy: String
    public let source: String
    public let source_label: String
    public let checked: Bool

    public init(
        field: String,
        label: String,
        value: String,
        copy: String,
        source: String = "rule",
        source_label: String = "from the email",
        checked: Bool = true
    ) {
        self.field = field
        self.label = label
        self.value = value
        self.copy = copy
        self.source = source
        self.source_label = source_label
        self.checked = checked
    }
}

public struct MxrRecordSubscriptionsEnvelope: Codable, Sendable {
    public let kind: String?
    public let subscriptions: MxrRecordSubscriptionsData
}

public struct MxrRecordSubscriptionsData: Codable, Sendable {
    public let header: String
    public let subscriptions: [MxrRecordSubscription]
    public let signals: [MxrRecordSubscriptionSignal]
    public let live: UInt32
    public let ended: UInt32
    public let empty_state: String?

    enum CodingKeys: String, CodingKey {
        case header, subscriptions, signals, live, ended, empty_state
    }

    public init(
        header: String = "",
        subscriptions: [MxrRecordSubscription] = [],
        signals: [MxrRecordSubscriptionSignal] = [],
        live: UInt32 = 0,
        ended: UInt32 = 0,
        empty_state: String? = nil
    ) {
        self.header = header
        self.subscriptions = subscriptions
        self.signals = signals
        self.live = live
        self.ended = ended
        self.empty_state = empty_state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        header = try c.decodeIfPresent(String.self, forKey: .header) ?? ""
        subscriptions = try c.decodeIfPresent([MxrRecordSubscription].self, forKey: .subscriptions) ?? []
        signals = try c.decodeIfPresent([MxrRecordSubscriptionSignal].self, forKey: .signals) ?? []
        live = try c.decodeIfPresent(UInt32.self, forKey: .live) ?? 0
        ended = try c.decodeIfPresent(UInt32.self, forKey: .ended) ?? 0
        empty_state = try c.decodeIfPresent(String.self, forKey: .empty_state)
    }
}

public struct MxrRecordSubscription: Codable, Sendable, Identifiable {
    public let id: String
    public let account_id: String
    public let issuer: String
    public let product: String?
    public let title: String
    public let cadence: String
    public let cadence_label: String
    public let amount: MxrAmount?
    public let yearly_cost: MxrAmount?
    public let last_charge: Date
    public let next_expected: Date?
    public let status: String
    public let status_reason: String
    public let price_changes: [MxrPriceChange]
    public let record_id: String
    public let thread_id: String?

    enum CodingKeys: String, CodingKey {
        case id, account_id, issuer, product, title, cadence, cadence_label, amount
        case yearly_cost, last_charge, next_expected, status, status_reason
        case price_changes, record_id, thread_id
    }

    public init(
        id: String,
        account_id: String,
        issuer: String,
        product: String? = nil,
        title: String,
        cadence: String = "monthly",
        cadence_label: String = "monthly",
        amount: MxrAmount?,
        yearly_cost: MxrAmount? = nil,
        last_charge: Date = .now,
        next_expected: Date? = nil,
        status: String = "active",
        status_reason: String = "",
        price_changes: [MxrPriceChange] = [],
        record_id: String,
        thread_id: String? = nil
    ) {
        self.id = id
        self.account_id = account_id
        self.issuer = issuer
        self.product = product
        self.title = title
        self.cadence = cadence
        self.cadence_label = cadence_label
        self.amount = amount
        self.yearly_cost = yearly_cost
        self.last_charge = last_charge
        self.next_expected = next_expected
        self.status = status
        self.status_reason = status_reason
        self.price_changes = price_changes
        self.record_id = record_id
        self.thread_id = thread_id
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        account_id = try c.decode(String.self, forKey: .account_id)
        issuer = try c.decodeIfPresent(String.self, forKey: .issuer) ?? ""
        product = try c.decodeIfPresent(String.self, forKey: .product)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? issuer
        cadence = try c.decodeIfPresent(String.self, forKey: .cadence) ?? "monthly"
        cadence_label = try c.decodeIfPresent(String.self, forKey: .cadence_label) ?? cadence
        amount = try c.decodeIfPresent(MxrAmount.self, forKey: .amount)
        yearly_cost = try c.decodeIfPresent(MxrAmount.self, forKey: .yearly_cost)
        last_charge = try c.decodeIfPresent(Date.self, forKey: .last_charge) ?? .now
        next_expected = try c.decodeIfPresent(Date.self, forKey: .next_expected)
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? "active"
        status_reason = try c.decodeIfPresent(String.self, forKey: .status_reason) ?? ""
        price_changes = try c.decodeIfPresent([MxrPriceChange].self, forKey: .price_changes) ?? []
        record_id = try c.decodeIfPresent(String.self, forKey: .record_id) ?? id
        thread_id = try c.decodeIfPresent(String.self, forKey: .thread_id)
    }
}

public struct MxrPriceChange: Codable, Sendable {
    public let date: Date
    public let from: MxrAmount
    public let to: MxrAmount
    public let label: String
}

public struct MxrRecordSubscriptionSignal: Codable, Sendable, Identifiable {
    public var id: String { "\(subscription_id)-\(kind)" }
    public let kind: String
    public let subscription_id: String
    public let record_id: String
    public let at: Date
    public let label: String
}

public struct MxrRecordAnswerEnvelope: Codable, Sendable {
    public let kind: String?
    public let answer: MxrRecordAnswerData
}

public struct MxrRecordAnswerData: Codable, Sendable {
    public let query: String
    public let asked: String
    public let mode: String
    public let answer: MxrRecordAnswerCard?
    public let also: [MxrRecordItem]
    public let matching: UInt32

    enum CodingKeys: String, CodingKey { case query, asked, mode, answer, also, matching }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        query = try c.decodeIfPresent(String.self, forKey: .query) ?? ""
        asked = try c.decodeIfPresent(String.self, forKey: .asked) ?? "any"
        mode = try c.decodeIfPresent(String.self, forKey: .mode) ?? "answer"
        answer = try c.decodeIfPresent(MxrRecordAnswerCard.self, forKey: .answer)
        also = try c.decodeIfPresent([MxrRecordItem].self, forKey: .also) ?? []
        matching = try c.decodeIfPresent(UInt32.self, forKey: .matching) ?? 0
    }
}

public struct MxrRecordAnswerCard: Codable, Sendable {
    public let record: MxrRecordItem
    public let field: String
    public let label: String
    public let value: String
    public let copy: String
}

public struct MxrArrivalsEnvelope: Codable, Sendable {
    public let kind: String?
    public let arrivals: MxrArrivalsData
}

public struct MxrClassificationReport: Codable, Sendable {
    public let fallback: UInt32
    public let pending_body: UInt32
    public let truncated: Bool

    enum CodingKeys: String, CodingKey {
        case fallback, pending_body, truncated
    }

    public init(fallback: UInt32 = 0, pending_body: UInt32 = 0, truncated: Bool = false) {
        self.fallback = fallback
        self.pending_body = pending_body
        self.truncated = truncated
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        fallback = try c.decodeIfPresent(UInt32.self, forKey: .fallback) ?? 0
        pending_body = try c.decodeIfPresent(UInt32.self, forKey: .pending_body) ?? 0
        truncated = try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false
    }
}

public struct MxrScreenerQueueEnvelope: Codable, Sendable {
    public let kind: String?
    public let entries: [MxrScreenerQueueEntry]
}

public struct MxrScreenerQueueEntry: Codable, Sendable, Identifiable {
    public var id: String { "\(account_id):\(sender_email.lowercased())" }
    public let account_id: String
    public let sender_email: String
    public let display_name: String?
    public let message_count: UInt32
    public let latest_subject: String
    public let latest_at: Date

    enum CodingKeys: String, CodingKey {
        case account_id, sender_email, display_name, message_count, latest_subject, latest_at
    }

    public init(
        account_id: String = "",
        sender_email: String,
        display_name: String? = nil,
        message_count: UInt32 = 1,
        latest_subject: String = "",
        latest_at: Date = .now
    ) {
        self.account_id = account_id
        self.sender_email = sender_email
        self.display_name = display_name
        self.message_count = message_count
        self.latest_subject = latest_subject
        self.latest_at = latest_at
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decodeIfPresent(String.self, forKey: .account_id) ?? ""
        sender_email = try c.decodeIfPresent(String.self, forKey: .sender_email) ?? ""
        display_name = try c.decodeIfPresent(String.self, forKey: .display_name)
        message_count = try c.decodeIfPresent(UInt32.self, forKey: .message_count) ?? 1
        latest_subject = try c.decodeIfPresent(String.self, forKey: .latest_subject) ?? ""
        latest_at = try c.decodeIfPresent(Date.self, forKey: .latest_at) ?? .now
    }

    public func withAccountID(_ accountID: String) -> MxrScreenerQueueEntry {
        MxrScreenerQueueEntry(
            account_id: accountID,
            sender_email: sender_email,
            display_name: display_name,
            message_count: message_count,
            latest_subject: latest_subject,
            latest_at: latest_at
        )
    }
}

public struct MxrTodoCatchupEnvelope: Codable, Sendable {
    public let kind: String?
    public let catchup: MxrTodoCatchupData
}

public struct MxrTodoCatchupData: Codable, Sendable {
    public let title: String
    public let why: String
    public let window_days: UInt32
    public let todos: [MxrTodoItem]
    public let overflow_count: UInt32
    public let already_over_line: String?

    enum CodingKeys: String, CodingKey {
        case title, why, window_days, todos, overflow_count, already_over_line
    }

    public init(
        title: String = "",
        why: String = "",
        window_days: UInt32 = 14,
        todos: [MxrTodoItem] = [],
        overflow_count: UInt32 = 0,
        already_over_line: String? = nil
    ) {
        self.title = title
        self.why = why
        self.window_days = window_days
        self.todos = todos
        self.overflow_count = overflow_count
        self.already_over_line = already_over_line
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        why = try c.decodeIfPresent(String.self, forKey: .why) ?? ""
        window_days = try c.decodeIfPresent(UInt32.self, forKey: .window_days) ?? 14
        todos = try c.decodeIfPresent([MxrTodoItem].self, forKey: .todos) ?? []
        overflow_count = try c.decodeIfPresent(UInt32.self, forKey: .overflow_count) ?? 0
        already_over_line = try c.decodeIfPresent(String.self, forKey: .already_over_line)
    }
}

public struct MxrArrivalsData: Codable, Sendable {
    public let classification_report: MxrClassificationReport?
    public let generated_at: Date
    public let since: Date
    public let until: Date
    public let since_label: String
    public let total: UInt32
    public let counts: [MxrArrivalCount]
    public let line: String
    public let clear_line: String?
    public let not_sure: [MxrNotSureItem]
    public let not_sure_pending_total: UInt32
    public let not_sure_line: String?
    public let never_bury: String

    enum CodingKeys: String, CodingKey {
        case classification_report, generated_at, since, until, since_label, total, counts, line
        case clear_line, not_sure, not_sure_pending_total, not_sure_line, never_bury
    }

    public init(
        classification_report: MxrClassificationReport? = nil,
        generated_at: Date = .now,
        since: Date = .now,
        until: Date = .now,
        since_label: String = "earlier today",
        total: UInt32 = 0,
        counts: [MxrArrivalCount] = [],
        line: String = "",
        clear_line: String? = nil,
        not_sure: [MxrNotSureItem] = [],
        not_sure_pending_total: UInt32 = 0,
        not_sure_line: String? = nil,
        never_bury: String = ""
    ) {
        self.classification_report = classification_report
        self.generated_at = generated_at
        self.since = since
        self.until = until
        self.since_label = since_label
        self.total = total
        self.counts = counts
        self.line = line
        self.clear_line = clear_line
        self.not_sure = not_sure
        self.not_sure_pending_total = not_sure_pending_total
        self.not_sure_line = not_sure_line
        self.never_bury = never_bury
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        classification_report = try c.decodeIfPresent(MxrClassificationReport.self, forKey: .classification_report)
        generated_at = try c.decodeIfPresent(Date.self, forKey: .generated_at) ?? .now
        since = try c.decodeIfPresent(Date.self, forKey: .since) ?? .now
        until = try c.decodeIfPresent(Date.self, forKey: .until) ?? .now
        since_label = try c.decodeIfPresent(String.self, forKey: .since_label) ?? ""
        total = try c.decodeIfPresent(UInt32.self, forKey: .total) ?? 0
        counts = try c.decodeIfPresent([MxrArrivalCount].self, forKey: .counts) ?? []
        line = try c.decodeIfPresent(String.self, forKey: .line) ?? ""
        clear_line = try c.decodeIfPresent(String.self, forKey: .clear_line)
        not_sure = try c.decodeIfPresent([MxrNotSureItem].self, forKey: .not_sure) ?? []
        not_sure_pending_total = try c.decodeIfPresent(UInt32.self, forKey: .not_sure_pending_total) ?? UInt32(not_sure.count)
        not_sure_line = try c.decodeIfPresent(String.self, forKey: .not_sure_line)
        never_bury = try c.decodeIfPresent(String.self, forKey: .never_bury) ?? ""
    }
}

public struct MxrArrivalCount: Codable, Sendable, Identifiable {
    public var id: String { bucket }
    public let bucket: String
    public let count: UInt32
    public let label: String

    public init(bucket: String, count: UInt32, label: String) {
        self.bucket = bucket
        self.count = count
        self.label = label
    }
}

public struct MxrNotSureItem: Codable, Sendable, Identifiable {
    public var id: String { message_id }
    public let account_id: String
    public let message_id: String
    public let thread_id: String
    public let sender_email: String
    public let sender_name: String?
    public let subject: String
    public let mode: String
    public let line: String
    public let choices: [MxrMoveChoice]

    public init(
        account_id: String,
        message_id: String,
        thread_id: String,
        sender_email: String,
        sender_name: String?,
        subject: String,
        mode: String,
        line: String,
        choices: [MxrMoveChoice]
    ) {
        self.account_id = account_id
        self.message_id = message_id
        self.thread_id = thread_id
        self.sender_email = sender_email
        self.sender_name = sender_name
        self.subject = subject
        self.mode = mode
        self.line = line
        self.choices = choices
    }
}

public struct MxrMoveChoice: Codable, Sendable, Identifiable {
    public var id: String { mode }
    public let mode: String
    public let label: String
    public let key: String

    public init(mode: String, label: String, key: String) {
        self.mode = mode
        self.label = label
        self.key = key
    }
}

public struct MxrArrivalListEnvelope: Codable, Sendable {
    public let kind: String?
    public let list: MxrArrivalListData
}

public struct MxrArrivalListData: Codable, Sendable {
    public let since: Date
    public let until: Date
    public let bucket: String?
    public let total: UInt32
    public let items: [MxrArrivalItem]
}

public struct MxrArrivalItem: Codable, Sendable, Identifiable {
    public var id: String { message_id }
    public let account_id: String
    public let message_id: String
    public let thread_id: String
    public let sender_email: String
    public let sender_name: String?
    public let subject: String
    public let date: Date
    public let arrived_in: String
    public let bucket: String
    public let reason: String?
    public let chip: String
    public let moved: Bool
    public let not_sure: Bool
    public let unread: Bool
}

public struct MxrCorrectionsEnvelope: Codable, Sendable {
    public let kind: String?
    public let corrections: [MxrCorrectionItem]
}

public struct MxrCorrectionItem: Codable, Sendable, Identifiable {
    public let id: Int64
    public let account_id: String
    public let scope: String
    public let message_id: String?
    public let sender_email: String
    public let from_mode: String
    public let to_mode: String
    public let rule: String?
    public let source: String
    public let created_at: Date
    public let undone_at: Date?

    public init(
        id: Int64,
        account_id: String,
        scope: String,
        message_id: String? = nil,
        sender_email: String,
        from_mode: String,
        to_mode: String,
        rule: String? = nil,
        source: String = "move",
        created_at: Date = .now,
        undone_at: Date? = nil
    ) {
        self.id = id
        self.account_id = account_id
        self.scope = scope
        self.message_id = message_id
        self.sender_email = sender_email
        self.from_mode = from_mode
        self.to_mode = to_mode
        self.rule = rule
        self.source = source
        self.created_at = created_at
        self.undone_at = undone_at
    }
}

public struct MxrMoveOutcomeEnvelope: Codable, Sendable {
    public let kind: String?
    public let outcome: MxrMoveOutcome
}

public struct MxrMoveOutcome: Codable, Sendable {
    public let message_id: String
    public let thread_id: String
    public let from: String
    public let to: String
    public let sender: Bool
    public let dry_run: Bool
    public let copy: String
    public let correction_id: Int64?
}

public struct MxrModeDoneEnvelope: Codable, Sendable {
    public let kind: String?
    public let items: [MxrModeDoneOutcome]
    public let dry_run: Bool
    public let mutation_id: String?

    enum CodingKeys: String, CodingKey { case kind, items, dry_run, mutation_id }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        kind = try c.decodeIfPresent(String.self, forKey: .kind)
        items = try c.decodeIfPresent([MxrModeDoneOutcome].self, forKey: .items) ?? []
        dry_run = try c.decodeIfPresent(Bool.self, forKey: .dry_run) ?? false
        mutation_id = try c.decodeIfPresent(String.self, forKey: .mutation_id)
    }
}

public struct MxrModeDoneOutcome: Codable, Sendable {
    public let thread_id: String
    public let mode: String
    public let marked: Bool
    public let copy: String
    public let error: String?
}

public struct MxrModeMembershipEnvelope: Codable, Sendable {
    public let kind: String?
    public let threads: [MxrThreadModes]
}

public struct MxrThreadModes: Codable, Sendable {
    public let account_id: String
    public let thread_id: String
    public let subject: String
    public let modes: [MxrModeMembership]
    public let done_in: [String]
    public let in_inbox: Bool
    public let new_sender: MxrScreenerQuestion?

    enum CodingKeys: String, CodingKey {
        case account_id, thread_id, subject, modes, done_in, in_inbox, new_sender
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decode(String.self, forKey: .account_id)
        thread_id = try c.decode(String.self, forKey: .thread_id)
        subject = try c.decodeIfPresent(String.self, forKey: .subject) ?? ""
        modes = try c.decodeIfPresent([MxrModeMembership].self, forKey: .modes) ?? []
        done_in = try c.decodeIfPresent([String].self, forKey: .done_in) ?? []
        in_inbox = try c.decodeIfPresent(Bool.self, forKey: .in_inbox) ?? false
        new_sender = try c.decodeIfPresent(MxrScreenerQuestion.self, forKey: .new_sender)
    }
}

public struct MxrModeMembership: Codable, Sendable, Identifiable {
    public var id: String { mode }
    public let mode: String
    public let name: String
    public let reason: String
    public let also_in: String
}

public struct MxrMailboxResponse: Codable, Sendable {
    public let sidebar: MxrSidebarPayload?
    public let mailbox: MxrMailboxPage
}

public struct MxrSidebarPayload: Codable, Sendable {
    public let sections: [MxrSidebarSection]

    enum CodingKeys: String, CodingKey { case sections }

    public init(sections: [MxrSidebarSection] = []) {
        self.sections = sections
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        sections = try c.decodeIfPresent([MxrSidebarSection].self, forKey: .sections) ?? []
    }
}

public struct MxrSidebarSection: Codable, Sendable, Identifiable {
    public let id: String
    public let title: String
    public let items: [MxrSidebarItem]
}

public struct MxrSidebarItem: Codable, Sendable, Identifiable {
    public let id: String
    public let label: String
    public let accountId: String?
    public let unread: UInt32
    public let total: UInt32
    public let active: Bool
    public let lens: MxrSidebarLens
    public let color: String?

    enum CodingKeys: String, CodingKey {
        case id, label, accountId, unread, total, active, lens, color
    }

    public init(
        id: String,
        label: String,
        accountId: String? = nil,
        unread: UInt32 = 0,
        total: UInt32 = 0,
        active: Bool = false,
        lens: MxrSidebarLens,
        color: String? = nil
    ) {
        self.id = id
        self.label = label
        self.accountId = accountId
        self.unread = unread
        self.total = total
        self.active = active
        self.lens = lens
        self.color = color
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        label = try c.decode(String.self, forKey: .label)
        accountId = try c.decodeIfPresent(String.self, forKey: .accountId)
        unread = try c.decodeIfPresent(UInt32.self, forKey: .unread) ?? 0
        total = try c.decodeIfPresent(UInt32.self, forKey: .total) ?? 0
        active = try c.decodeIfPresent(Bool.self, forKey: .active) ?? false
        lens = try c.decode(MxrSidebarLens.self, forKey: .lens)
        color = try c.decodeIfPresent(String.self, forKey: .color)
    }
}

public struct MxrSidebarLens: Codable, Sendable, Hashable {
    public let kind: String
    public let labelId: String?
    public let categoryId: String?
    public let savedSearch: String?

    public init(kind: String, labelId: String? = nil, categoryId: String? = nil, savedSearch: String? = nil) {
        self.kind = kind
        self.labelId = labelId
        self.categoryId = categoryId
        self.savedSearch = savedSearch
    }
}

public struct MxrMailboxPage: Codable, Sendable {
    public let lensLabel: String
    public let view: String
    public let counts: MxrMailboxCounts
    public let has_more: Bool
    public let next_offset: UInt32?
    public let groups: [MxrMessageGroup]

    public init(
        lensLabel: String = "Inbox",
        view: String = "threads",
        counts: MxrMailboxCounts = MxrMailboxCounts(unread: 0, total: 0),
        has_more: Bool = false,
        next_offset: UInt32? = nil,
        groups: [MxrMessageGroup] = []
    ) {
        self.lensLabel = lensLabel
        self.view = view
        self.counts = counts
        self.has_more = has_more
        self.next_offset = next_offset
        self.groups = groups
    }
}

public struct MxrMailboxCounts: Codable, Sendable {
    public let unread: UInt64
    public let total: UInt64

    public init(unread: UInt64, total: UInt64) {
        self.unread = unread
        self.total = total
    }
}

public struct MxrMessageGroup: Codable, Sendable, Identifiable {
    public let id: String
    public let label: String
    public let rows: [MxrMessageRow]

    public init(id: String, label: String, rows: [MxrMessageRow]) {
        self.id = id
        self.label = label
        self.rows = rows
    }
}

public struct MxrMessageLabel: Codable, Sendable, Identifiable, Equatable {
    public let id: String
    public let name: String
    public let kind: String
    public let color: String?

    public init(id: String, name: String, kind: String = "user", color: String? = nil) {
        self.id = id
        self.name = name
        self.kind = kind
        self.color = color
    }
}

public struct MxrMessageRow: Codable, Sendable, Identifiable {
    public let id: String
    public let kind: String
    public let account_id: String
    public let thread_id: String
    public let provider_id: String
    public let sender: String
    public let sender_detail: String?
    public let subject: String
    public let snippet: String
    public let date: Date
    public let date_label: String
    public let date_full: String
    public let date_relative: String
    public let to: [MxrAddress]
    public let cc: [MxrAddress]
    public let bcc: [MxrAddress]
    public let labels: [MxrMessageLabel]
    public let unread: Bool
    public let starred: Bool
    public let has_attachments: Bool
    public let message_count: UInt32?
    public let message_ids: [String]?
    public let starred_message_ids: [String]?
    public let participants: [MxrAddress]?

    enum CodingKeys: String, CodingKey {
        case id, kind, account_id, thread_id, provider_id, sender, sender_detail
        case subject, snippet, date, date_label, date_full, date_relative
        case to, cc, bcc, labels, unread, starred, has_attachments
        case message_count, message_ids, starred_message_ids, participants
    }

    public init(
        id: String,
        kind: String = "thread",
        account_id: String,
        thread_id: String,
        provider_id: String = "",
        sender: String,
        sender_detail: String? = nil,
        subject: String,
        snippet: String,
        date: Date,
        date_label: String = "",
        date_full: String = "",
        date_relative: String = "",
        to: [MxrAddress] = [],
        cc: [MxrAddress] = [],
        bcc: [MxrAddress] = [],
        labels: [MxrMessageLabel] = [],
        unread: Bool = false,
        starred: Bool = false,
        has_attachments: Bool = false,
        message_count: UInt32? = nil,
        message_ids: [String]? = nil,
        starred_message_ids: [String]? = nil,
        participants: [MxrAddress]? = nil
    ) {
        self.id = id
        self.kind = kind
        self.account_id = account_id
        self.thread_id = thread_id
        self.provider_id = provider_id
        self.sender = sender
        self.sender_detail = sender_detail
        self.subject = subject
        self.snippet = snippet
        self.date = date
        self.date_label = date_label
        self.date_full = date_full
        self.date_relative = date_relative
        self.to = to
        self.cc = cc
        self.bcc = bcc
        self.labels = labels
        self.unread = unread
        self.starred = starred
        self.has_attachments = has_attachments
        self.message_count = message_count
        self.message_ids = message_ids
        self.starred_message_ids = starred_message_ids
        self.participants = participants
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "thread"
        account_id = try c.decode(String.self, forKey: .account_id)
        thread_id = try c.decode(String.self, forKey: .thread_id)
        provider_id = try c.decodeIfPresent(String.self, forKey: .provider_id) ?? ""
        sender = try c.decodeIfPresent(String.self, forKey: .sender) ?? ""
        sender_detail = try c.decodeIfPresent(String.self, forKey: .sender_detail)
        subject = try c.decodeIfPresent(String.self, forKey: .subject) ?? ""
        snippet = try c.decodeIfPresent(String.self, forKey: .snippet) ?? ""
        date = try c.decodeIfPresent(Date.self, forKey: .date) ?? .now
        date_label = try c.decodeIfPresent(String.self, forKey: .date_label) ?? ""
        date_full = try c.decodeIfPresent(String.self, forKey: .date_full) ?? ""
        date_relative = try c.decodeIfPresent(String.self, forKey: .date_relative) ?? ""
        to = try c.decodeIfPresent([MxrAddress].self, forKey: .to) ?? []
        cc = try c.decodeIfPresent([MxrAddress].self, forKey: .cc) ?? []
        bcc = try c.decodeIfPresent([MxrAddress].self, forKey: .bcc) ?? []
        labels = try c.decodeIfPresent([MxrMessageLabel].self, forKey: .labels) ?? []
        unread = try c.decodeIfPresent(Bool.self, forKey: .unread) ?? false
        starred = try c.decodeIfPresent(Bool.self, forKey: .starred) ?? false
        has_attachments = try c.decodeIfPresent(Bool.self, forKey: .has_attachments) ?? false
        message_count = try c.decodeIfPresent(UInt32.self, forKey: .message_count)
        message_ids = try c.decodeIfPresent([String].self, forKey: .message_ids)
        starred_message_ids = try c.decodeIfPresent([String].self, forKey: .starred_message_ids)
        participants = try c.decodeIfPresent([MxrAddress].self, forKey: .participants)
    }

    public var allMessageIDs: [String] {
        if let message_ids, !message_ids.isEmpty { return message_ids }
        return [id]
    }
}

public struct MxrThreadResponse: Codable, Sendable {
    public let thread: MxrThreadInfo
    public let messages: [MxrMessageRow]
    public let bodies: [MxrMessageBody]
    public let summary: MxrThreadSummary?
    public let reader_mode: String
    public let total_messages: UInt32
    public let has_earlier: Bool
    public let earlier_before: String?
    public let has_later: Bool
    public let later_after: String?

    enum CodingKeys: String, CodingKey {
        case thread, messages, bodies, summary, reader_mode, total_messages
        case has_earlier, earlier_before, has_later, later_after
    }

    public init(
        thread: MxrThreadInfo,
        messages: [MxrMessageRow],
        bodies: [MxrMessageBody],
        summary: MxrThreadSummary? = nil,
        reader_mode: String = "reader",
        total_messages: UInt32? = nil,
        has_earlier: Bool = false,
        earlier_before: String? = nil,
        has_later: Bool = false,
        later_after: String? = nil
    ) {
        self.thread = thread
        self.messages = messages
        self.bodies = bodies
        self.summary = summary
        self.reader_mode = reader_mode
        self.total_messages = total_messages ?? UInt32(messages.count)
        self.has_earlier = has_earlier
        self.earlier_before = earlier_before
        self.has_later = has_later
        self.later_after = later_after
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        thread = try c.decode(MxrThreadInfo.self, forKey: .thread)
        messages = try c.decodeIfPresent([MxrMessageRow].self, forKey: .messages) ?? []
        bodies = try c.decodeIfPresent([MxrMessageBody].self, forKey: .bodies) ?? []
        summary = try c.decodeIfPresent(MxrThreadSummary.self, forKey: .summary)
        reader_mode = try c.decodeIfPresent(String.self, forKey: .reader_mode) ?? "reader"
        total_messages = try c.decodeIfPresent(UInt32.self, forKey: .total_messages) ?? UInt32(messages.count)
        has_earlier = try c.decodeIfPresent(Bool.self, forKey: .has_earlier) ?? false
        earlier_before = try c.decodeIfPresent(String.self, forKey: .earlier_before)
        has_later = try c.decodeIfPresent(Bool.self, forKey: .has_later) ?? false
        later_after = try c.decodeIfPresent(String.self, forKey: .later_after)
    }

    public func body(for messageID: String) -> MxrMessageBody? {
        bodies.first { $0.message_id == messageID }
    }
}

public struct MxrThreadInfo: Codable, Sendable {
    public let id: String
    public let account_id: String
    public let subject: String

    enum CodingKeys: String, CodingKey { case id, account_id, subject }

    public init(id: String, account_id: String, subject: String) {
        self.id = id
        self.account_id = account_id
        self.subject = subject
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        account_id = try c.decode(String.self, forKey: .account_id)
        subject = try c.decodeIfPresent(String.self, forKey: .subject) ?? ""
    }
}

public struct MxrThreadSummary: Codable, Sendable {
    public let summary: String?
    public let gist: String?
    public let text: String?
    public let model: String?
    public let provenance: String?

    public var displayText: String {
        gist ?? summary ?? text ?? ""
    }
}

public struct MxrMessageMetadata: Codable, Sendable, Equatable {
    public let reply_to: [MxrAddress]

    enum CodingKeys: String, CodingKey { case reply_to }

    public init(reply_to: [MxrAddress] = []) {
        self.reply_to = reply_to
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        reply_to = try c.decodeIfPresent([MxrAddress].self, forKey: .reply_to) ?? []
    }
}

public struct MxrMessageBody: Codable, Sendable, Identifiable {
    public var id: String { message_id }
    public let message_id: String
    public let text_plain: String?
    public let text_html: String?
    public let attachments: [MxrAttachmentMeta]
    public let metadata: MxrMessageMetadata?

    enum CodingKeys: String, CodingKey { case message_id, text_plain, text_html, attachments, metadata }

    public init(
        message_id: String,
        text_plain: String?,
        text_html: String?,
        attachments: [MxrAttachmentMeta] = [],
        metadata: MxrMessageMetadata? = nil
    ) {
        self.message_id = message_id
        self.text_plain = text_plain
        self.text_html = text_html
        self.attachments = attachments
        self.metadata = metadata
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        message_id = try c.decode(String.self, forKey: .message_id)
        text_plain = try c.decodeIfPresent(String.self, forKey: .text_plain)
        text_html = try c.decodeIfPresent(String.self, forKey: .text_html)
        attachments = try c.decodeIfPresent([MxrAttachmentMeta].self, forKey: .attachments) ?? []
        metadata = try c.decodeIfPresent(MxrMessageMetadata.self, forKey: .metadata)
    }
}

public struct MxrAttachmentMeta: Codable, Sendable, Identifiable {
    public let id: String
    public let filename: String
    public let mime_type: String
    public let size_bytes: UInt64
    public let content_id: String?
    public let is_inline: Bool

    enum CodingKeys: String, CodingKey {
        case id, attachment_id, filename, mime_type, size_bytes, content_id, is_inline
    }

    public init(
        id: String,
        filename: String,
        mime_type: String,
        size_bytes: UInt64,
        content_id: String? = nil,
        is_inline: Bool = false
    ) {
        self.id = id
        self.filename = filename
        self.mime_type = mime_type
        self.size_bytes = size_bytes
        self.content_id = content_id
        self.is_inline = is_inline
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id)
            ?? c.decodeIfPresent(String.self, forKey: .attachment_id)
            ?? UUID().uuidString
        filename = try c.decodeIfPresent(String.self, forKey: .filename) ?? "Attachment"
        mime_type = try c.decodeIfPresent(String.self, forKey: .mime_type) ?? "application/octet-stream"
        size_bytes = try c.decodeIfPresent(UInt64.self, forKey: .size_bytes) ?? 0
        content_id = try c.decodeIfPresent(String.self, forKey: .content_id)
        is_inline = try c.decodeIfPresent(Bool.self, forKey: .is_inline) ?? (content_id != nil)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(filename, forKey: .filename)
        try c.encode(mime_type, forKey: .mime_type)
        try c.encode(size_bytes, forKey: .size_bytes)
        try c.encodeIfPresent(content_id, forKey: .content_id)
        try c.encode(is_inline, forKey: .is_inline)
    }
}

public struct MxrAttachmentTransferMeta: Codable, Sendable {
    public let message_id: String
    public let attachment_id: String
    public let filename: String
    public let mime_type: String
    public let length_bytes: UInt64
    public let sha256: String
    public let max_chunk_bytes: UInt64
}

public struct MxrAttachmentChunk: Codable, Sendable {
    public let message_id: String
    public let attachment_id: String
    public let offset: UInt64
    public let data_base64: String
}

public struct MxrSearchPage: Codable, Sendable {
    public let scope: String
    public let sort: String
    public let mode: String
    public let total: UInt32
    public let has_more: Bool
    public let next_offset: UInt32?
    public let groups: [MxrMessageGroup]
}

public struct MxrSavedSearchesEnvelope: Codable, Sendable {
    public let kind: String?
    public let searches: [MxrSavedSearch]

    enum CodingKeys: String, CodingKey { case kind, searches, saved_searches }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        kind = try c.decodeIfPresent(String.self, forKey: .kind)
        searches = try c.decodeIfPresent([MxrSavedSearch].self, forKey: .searches)
            ?? c.decodeIfPresent([MxrSavedSearch].self, forKey: .saved_searches)
            ?? []
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(kind, forKey: .kind)
        try c.encode(searches, forKey: .searches)
    }
}

public struct MxrSavedSearch: Codable, Sendable, Identifiable {
    public var id: String { name }
    public let name: String
    public let query: String
    public let unread_count: UInt32?

    public init(name: String, query: String, unread_count: UInt32? = nil) {
        self.name = name
        self.query = query
        self.unread_count = unread_count
    }
}

public struct MxrDraftsEnvelope: Codable, Sendable {
    public let drafts: [MxrDraftSummary]
}

public struct MxrDraftSummary: Codable, Sendable, Identifiable {
    public let id: String
    public let account_id: String
    public let subject: String
    public let recipients: [String]
    public let updated_at: Date
    public let attachment_count: UInt32
    public let revision: Int64
    public let send_at: Date?
    public let sync_state: String?
    public let conflict: Bool

    enum CodingKeys: String, CodingKey {
        case id, account_id, subject, recipients, updated_at, attachment_count
        case revision, send_at, sync_state, conflict
    }

    public init(
        id: String,
        account_id: String,
        subject: String,
        recipients: [String],
        updated_at: Date,
        attachment_count: UInt32 = 0,
        revision: Int64 = 1,
        send_at: Date? = nil,
        sync_state: String? = nil,
        conflict: Bool = false
    ) {
        self.id = id
        self.account_id = account_id
        self.subject = subject
        self.recipients = recipients
        self.updated_at = updated_at
        self.attachment_count = attachment_count
        self.revision = revision
        self.send_at = send_at
        self.sync_state = sync_state
        self.conflict = conflict
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        account_id = try c.decode(String.self, forKey: .account_id)
        subject = try c.decodeIfPresent(String.self, forKey: .subject) ?? ""
        recipients = try c.decodeIfPresent([String].self, forKey: .recipients) ?? []
        updated_at = try c.decodeIfPresent(Date.self, forKey: .updated_at) ?? .now
        attachment_count = try c.decodeIfPresent(UInt32.self, forKey: .attachment_count) ?? 0
        revision = try c.decodeIfPresent(Int64.self, forKey: .revision) ?? 1
        send_at = try c.decodeIfPresent(Date.self, forKey: .send_at)
        sync_state = try c.decodeIfPresent(String.self, forKey: .sync_state)
        conflict = try c.decodeIfPresent(Bool.self, forKey: .conflict) ?? false
    }
}

public struct MxrSnoozedEnvelope: Codable, Sendable {
    public let snoozed: [MxrSnoozedItem]
}

public struct MxrSnoozedItem: Codable, Sendable, Identifiable {
    public var id: String { message_id }
    public let message_id: String
    public let thread_id: String?
    public let account_id: String?
    public let subject: String?
    public let sender: String?
    public let wake_at: Date

    enum CodingKeys: String, CodingKey {
        case message_id, thread_id, account_id, subject, sender, wake_at, until
    }

    public init(message_id: String, thread_id: String?, account_id: String?, subject: String?, sender: String?, wake_at: Date) {
        self.message_id = message_id
        self.thread_id = thread_id
        self.account_id = account_id
        self.subject = subject
        self.sender = sender
        self.wake_at = wake_at
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        message_id = try c.decode(String.self, forKey: .message_id)
        thread_id = try c.decodeIfPresent(String.self, forKey: .thread_id)
        account_id = try c.decodeIfPresent(String.self, forKey: .account_id)
        subject = try c.decodeIfPresent(String.self, forKey: .subject)
        sender = try c.decodeIfPresent(String.self, forKey: .sender)
        wake_at = try c.decodeIfPresent(Date.self, forKey: .wake_at)
            ?? c.decodeIfPresent(Date.self, forKey: .until)
            ?? .now
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(message_id, forKey: .message_id)
        try c.encodeIfPresent(thread_id, forKey: .thread_id)
        try c.encodeIfPresent(account_id, forKey: .account_id)
        try c.encodeIfPresent(subject, forKey: .subject)
        try c.encodeIfPresent(sender, forKey: .sender)
        try c.encode(wake_at, forKey: .wake_at)
    }
}

public struct MxrSnoozePresetsEnvelope: Codable, Sendable {
    public let presets: [MxrSnoozePreset]
}

public struct MxrSnoozePreset: Codable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let label: String
    public let wakeAt: Date
    public let description: String?

    public init(id: String, name: String, label: String, wakeAt: Date, description: String? = nil) {
        self.id = id
        self.name = name
        self.label = label
        self.wakeAt = wakeAt
        self.description = description
    }
}

public struct MxrTimeResolveResponse: Codable, Sendable {
    public let resolved_at: Date?
    public let iso: String?
    public let label: String?
    public let valid: Bool?
}

public struct MxrMutationEnvelope: Codable, Sendable {
    public let ok: Bool
    public let result: MxrMutationResult?
}

public struct MxrMutationResult: Codable, Sendable {
    public let requested: UInt32
    public let succeeded: UInt32
    public let mutation_id: String?
    public let undo_unavailable: Bool

    enum CodingKeys: String, CodingKey { case requested, succeeded, mutation_id, undo_unavailable }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        requested = try c.decodeIfPresent(UInt32.self, forKey: .requested) ?? 0
        succeeded = try c.decodeIfPresent(UInt32.self, forKey: .succeeded) ?? 0
        mutation_id = try c.decodeIfPresent(String.self, forKey: .mutation_id)
        undo_unavailable = try c.decodeIfPresent(Bool.self, forKey: .undo_unavailable) ?? false
    }
}

public struct MxrComposeSessionEnvelope: Codable, Sendable {
    public let session: MxrComposeSession
}

public struct MxrComposeSession: Codable, Sendable {
    public let draftPath: String
    public let draftId: String
    public let revision: Int64
    public let accountId: String
    public let bodyMarkdown: String
    public let frontmatter: MxrComposeFrontmatter
    public let kind: String?
    public let draftIntent: String?

    public var composeKind: String? {
        if let kind, !kind.isEmpty, kind != "new" { return kind }
        switch draftIntent {
        case "reply", "reply_all", "forward": return draftIntent
        default: return kind
        }
    }

    enum CodingKeys: String, CodingKey {
        case draftPath, draftId, revision, accountId, bodyMarkdown, frontmatter, kind, draftIntent
    }

    public init(
        draftPath: String,
        draftId: String,
        revision: Int64,
        accountId: String,
        bodyMarkdown: String,
        frontmatter: MxrComposeFrontmatter,
        kind: String? = nil,
        draftIntent: String? = nil
    ) {
        self.draftPath = draftPath
        self.draftId = draftId
        self.revision = revision
        self.accountId = accountId
        self.bodyMarkdown = bodyMarkdown
        self.frontmatter = frontmatter
        self.kind = kind
        self.draftIntent = draftIntent
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        draftPath = try c.decodeIfPresent(String.self, forKey: .draftPath) ?? ""
        draftId = try c.decodeIfPresent(String.self, forKey: .draftId) ?? UUID().uuidString
        revision = try c.decodeIfPresent(Int64.self, forKey: .revision) ?? 1
        accountId = try c.decodeIfPresent(String.self, forKey: .accountId) ?? ""
        bodyMarkdown = try c.decodeIfPresent(String.self, forKey: .bodyMarkdown) ?? ""
        frontmatter = try c.decodeIfPresent(MxrComposeFrontmatter.self, forKey: .frontmatter) ?? MxrComposeFrontmatter()
        kind = try c.decodeIfPresent(String.self, forKey: .kind)
        draftIntent = try c.decodeIfPresent(String.self, forKey: .draftIntent)
    }
}

public struct MxrComposeFrontmatter: Codable, Sendable {
    public let from: String?
    public let to: [String]
    public let cc: [String]
    public let bcc: [String]
    public let subject: String
    public let attach: [String]

    enum CodingKeys: String, CodingKey { case from, to, cc, bcc, subject, attach }

    public init(
        from: String? = nil,
        to: [String] = [],
        cc: [String] = [],
        bcc: [String] = [],
        subject: String = "",
        attach: [String] = []
    ) {
        self.from = from
        self.to = to
        self.cc = cc
        self.bcc = bcc
        self.subject = subject
        self.attach = attach
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        from = try c.decodeIfPresent(String.self, forKey: .from)
        to = Self.decodeAddressList(c, forKey: .to)
        cc = Self.decodeAddressList(c, forKey: .cc)
        bcc = Self.decodeAddressList(c, forKey: .bcc)
        subject = try c.decodeIfPresent(String.self, forKey: .subject) ?? ""
        attach = (try? c.decodeIfPresent([String].self, forKey: .attach)) ?? []
    }

    private static func decodeAddressList(_ c: KeyedDecodingContainer<CodingKeys>, forKey key: CodingKeys) -> [String] {
        if let list = try? c.decode([String].self, forKey: key) {
            return list
        }
        if let raw = try? c.decode(String.self, forKey: key) {
            return raw.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        }
        return []
    }
}

public struct MxrSafetyCheckEnvelope: Codable, Sendable {
    public let report: MxrSafetyReport
}

public struct MxrSafetyReport: Codable, Sendable {
    public let warnings: [MxrSafetyWarning]
    public let override_safety_token: String?
    public let blocked: Bool

    enum CodingKeys: String, CodingKey { case warnings, findings, override_safety_token, blocked }

    public init(warnings: [MxrSafetyWarning] = [], override_safety_token: String? = nil, blocked: Bool = false) {
        self.warnings = warnings
        self.override_safety_token = override_safety_token
        self.blocked = blocked
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        warnings = try c.decodeIfPresent([MxrSafetyWarning].self, forKey: .warnings)
            ?? c.decodeIfPresent([MxrSafetyWarning].self, forKey: .findings)
            ?? []
        override_safety_token = try c.decodeIfPresent(String.self, forKey: .override_safety_token)
        blocked = try c.decodeIfPresent(Bool.self, forKey: .blocked) ?? false
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(warnings, forKey: .warnings)
        try c.encodeIfPresent(override_safety_token, forKey: .override_safety_token)
        try c.encode(blocked, forKey: .blocked)
    }
}

public struct MxrSafetyWarning: Codable, Sendable, Identifiable {
    public var id: String { "\(kind)-\(message)" }
    public let kind: String
    public let message: String
    public let severity: String?
}

public struct MxrComposeSendResponse: Codable, Sendable {
    public let ok: Bool
    public let operation_id: String?
    public let state: String?
    public let draft_id: String?
    public let message_id: String?
}

public struct MxrContactSuggestion: Codable, Sendable, Identifiable {
    public var id: String { email }
    public let name: String?
    public let email: String
}

public struct MxrChangesResponse: Codable, Sendable {
    public let cursor: String
    public let boot_id: String
    public let events: [MxrSequencedEvent]
    public let reset_required: Bool
    public let has_more: Bool
}

public struct MxrSequencedEvent: Codable, Sendable {
    public let seq: UInt64
    public let cursor: String
    public let event: MxrDaemonEvent
}

public struct MxrDaemonEvent: Codable, Sendable {
    public let event: String
    public let operation: String?
    public let boot_id: String?
    public let deadline_at: Date?
    public let account_id: String?
    public let message_id: String?
    public let draft_id: String?
    public let total: UInt32?
    public let assistant: MxrAskLiveEvent?

    enum CodingKeys: String, CodingKey {
        case event, operation, boot_id, deadline_at, account_id, message_id, draft_id, total
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        event = try c.decodeIfPresent(String.self, forKey: .event) ?? "Unknown"
        operation = try c.decodeIfPresent(String.self, forKey: .operation)
        boot_id = try c.decodeIfPresent(String.self, forKey: .boot_id)
        deadline_at = try c.decodeIfPresent(Date.self, forKey: .deadline_at)
        account_id = try c.decodeIfPresent(String.self, forKey: .account_id)
        message_id = try c.decodeIfPresent(String.self, forKey: .message_id)
        draft_id = try c.decodeIfPresent(String.self, forKey: .draft_id)
        total = try c.decodeIfPresent(UInt32.self, forKey: .total)
        assistant = event == "AssistantUpdated" ? (try? MxrAskLiveEvent(from: decoder)) : nil
    }
}

public struct MxrAPIErrorPayload: Codable, Sendable {
    public let error: String
    public let code: String?
}
