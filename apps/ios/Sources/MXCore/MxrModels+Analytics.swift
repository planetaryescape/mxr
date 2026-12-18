import Foundation

public struct MxrStorageBucket: Codable, Sendable, Identifiable, Hashable {
    public var id: String { key }
    public let key: String
    public let bytes: Int64
    public let count: Int64

    public init(key: String, bytes: Int64, count: Int64) {
        self.key = key
        self.bytes = bytes
        self.count = count
    }
}

public struct MxrLargestMessage: Codable, Sendable, Identifiable, Hashable {
    public var id: String { message_id }
    public let message_id: String
    public let from_email: String
    public let subject: String
    public let size_bytes: Int64
    public let date: Date

    public init(message_id: String, from_email: String, subject: String, size_bytes: Int64, date: Date) {
        self.message_id = message_id
        self.from_email = from_email
        self.subject = subject
        self.size_bytes = size_bytes
        self.date = date
    }
}

public struct MxrStaleThread: Codable, Sendable, Identifiable, Hashable {
    public var id: String { thread_id }
    public let thread_id: String
    public let latest_message_id: String
    public let latest_subject: String
    public let counterparty_email: String
    public let latest_date: Date
    public let days_stale: Int64

    public init(
        thread_id: String,
        latest_message_id: String,
        latest_subject: String,
        counterparty_email: String,
        latest_date: Date,
        days_stale: Int64
    ) {
        self.thread_id = thread_id
        self.latest_message_id = latest_message_id
        self.latest_subject = latest_subject
        self.counterparty_email = counterparty_email
        self.latest_date = latest_date
        self.days_stale = days_stale
    }
}

public struct MxrContactAsymmetry: Codable, Sendable, Identifiable, Hashable {
    public var id: String { email }
    public let email: String
    public let display_name: String?
    public let total_inbound: Int64
    public let total_outbound: Int64
    public let asymmetry: Double

    public init(email: String, display_name: String?, total_inbound: Int64, total_outbound: Int64, asymmetry: Double) {
        self.email = email
        self.display_name = display_name
        self.total_inbound = total_inbound
        self.total_outbound = total_outbound
        self.asymmetry = asymmetry
    }
}

public struct MxrContactDecay: Codable, Sendable, Identifiable, Hashable {
    public var id: String { email }
    public let email: String
    public let display_name: String?
    public let last_inbound_at: Date
    public let days_since_inbound: Int64

    public init(email: String, display_name: String?, last_inbound_at: Date, days_since_inbound: Int64) {
        self.email = email
        self.display_name = display_name
        self.last_inbound_at = last_inbound_at
        self.days_since_inbound = days_since_inbound
    }
}

public struct MxrResponseTimeBucket: Codable, Sendable, Hashable {
    public let upper_bound_seconds: Int64
    public let count: Int64

    public init(upper_bound_seconds: Int64, count: Int64) {
        self.upper_bound_seconds = upper_bound_seconds
        self.count = count
    }
}

public struct MxrResponseTimeSummary: Codable, Sendable {
    public let sample_count: Int64
    public let clock_p50_seconds: Double
    public let clock_p90_seconds: Double
    public let business_hours_p50_seconds: Double?
    public let business_hours_p90_seconds: Double?
    public let histogram: [MxrResponseTimeBucket]

    public init(
        sample_count: Int64,
        clock_p50_seconds: Double,
        clock_p90_seconds: Double,
        business_hours_p50_seconds: Double? = nil,
        business_hours_p90_seconds: Double? = nil,
        histogram: [MxrResponseTimeBucket] = []
    ) {
        self.sample_count = sample_count
        self.clock_p50_seconds = clock_p50_seconds
        self.clock_p90_seconds = clock_p90_seconds
        self.business_hours_p50_seconds = business_hours_p50_seconds
        self.business_hours_p90_seconds = business_hours_p90_seconds
        self.histogram = histogram
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        sample_count = try c.decodeIfPresent(Int64.self, forKey: .sample_count) ?? 0
        clock_p50_seconds = try c.decodeIfPresent(Double.self, forKey: .clock_p50_seconds) ?? 0
        clock_p90_seconds = try c.decodeIfPresent(Double.self, forKey: .clock_p90_seconds) ?? 0
        business_hours_p50_seconds = try c.decodeIfPresent(Double.self, forKey: .business_hours_p50_seconds)
        business_hours_p90_seconds = try c.decodeIfPresent(Double.self, forKey: .business_hours_p90_seconds)
        histogram = try c.decodeIfPresent([MxrResponseTimeBucket].self, forKey: .histogram) ?? []
    }
}

public struct MxrWrappedVolume: Codable, Sendable {
    public let inbound_count: Int64
    public let outbound_count: Int64
    public let thread_count: Int64
}

public struct MxrWrappedTimePatterns: Codable, Sendable {
    public let busiest_day_of_week: String?
    public let busiest_day_of_week_count: Int64
    public let busiest_hour_utc: Int?
    public let busiest_date: Date?
    public let busiest_date_count: Int64
    public let day_of_week_distribution: [Int64]

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        busiest_day_of_week = try c.decodeIfPresent(String.self, forKey: .busiest_day_of_week)
        busiest_day_of_week_count = try c.decodeIfPresent(Int64.self, forKey: .busiest_day_of_week_count) ?? 0
        busiest_hour_utc = try c.decodeIfPresent(Int.self, forKey: .busiest_hour_utc)
        busiest_date = try c.decodeIfPresent(Date.self, forKey: .busiest_date)
        busiest_date_count = try c.decodeIfPresent(Int64.self, forKey: .busiest_date_count) ?? 0
        day_of_week_distribution = try c.decodeIfPresent([Int64].self, forKey: .day_of_week_distribution) ?? []
    }

    public init(
        busiest_day_of_week: String?,
        busiest_day_of_week_count: Int64,
        busiest_hour_utc: Int?,
        busiest_date: Date?,
        busiest_date_count: Int64,
        day_of_week_distribution: [Int64]
    ) {
        self.busiest_day_of_week = busiest_day_of_week
        self.busiest_day_of_week_count = busiest_day_of_week_count
        self.busiest_hour_utc = busiest_hour_utc
        self.busiest_date = busiest_date
        self.busiest_date_count = busiest_date_count
        self.day_of_week_distribution = day_of_week_distribution
    }
}

public struct MxrWrappedContactRank: Codable, Sendable, Identifiable, Hashable {
    public var id: String { email }
    public let email: String
    public let display_name: String?
    public let count: Int64
}

public struct MxrWrappedTopContacts: Codable, Sendable {
    public let most_emailed_to_me: [MxrWrappedContactRank]

    public init(most_emailed_to_me: [MxrWrappedContactRank]) {
        self.most_emailed_to_me = most_emailed_to_me
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        most_emailed_to_me = try c.decodeIfPresent([MxrWrappedContactRank].self, forKey: .most_emailed_to_me) ?? []
    }
}

public struct MxrWrappedReplyExtreme: Codable, Sendable {
    public let counterparty_email: String
    public let latency_seconds: Double
}

public struct MxrWrappedReplyDiscipline: Codable, Sendable {
    public let sample_count: Int64
    public let clock_p50_seconds: Double
    public let clock_p90_seconds: Double
    public let fastest: MxrWrappedReplyExtreme?
    public let slowest: MxrWrappedReplyExtreme?
}

public struct MxrWrappedStorageBucket: Codable, Sendable {
    public let key: String
    public let bytes: Int64
}

public struct MxrWrappedStorage: Codable, Sendable {
    public let total_bytes: Int64
    public let top_mimetype: MxrWrappedStorageBucket?
    public let heaviest_message: MxrLargestMessage?
}

public struct MxrWrappedNewsletters: Codable, Sendable {
    public let unique_lists: Int64
    public let list_share_of_inbound_pct: Double
}

public struct MxrWrappedLongestThread: Codable, Sendable {
    public let thread_id: String
    public let subject: String
    public let message_count: Int64
}

public struct MxrWrappedMostGhosted: Codable, Sendable {
    public let email: String
    public let inbound_count: Int64
    public let outbound_count: Int64
}

public struct MxrWrappedSuperlatives: Codable, Sendable {
    public let longest_thread: MxrWrappedLongestThread?
    public let most_ghosted: MxrWrappedMostGhosted?
}

public struct MxrWrappedSummary: Codable, Sendable {
    public let window_start: Date
    public let window_end: Date
    public let volume: MxrWrappedVolume
    public let time_patterns: MxrWrappedTimePatterns
    public let top_contacts: MxrWrappedTopContacts
    public let reply_discipline: MxrWrappedReplyDiscipline?
    public let storage: MxrWrappedStorage
    public let newsletters: MxrWrappedNewsletters
    public let superlatives: MxrWrappedSuperlatives

    public var totalMessages: Int64 { volume.inbound_count + volume.outbound_count }
}

public struct MxrCadenceDriftRow: Codable, Sendable, Identifiable, Hashable {
    public var id: String { email }
    public let email: String
    public let display_name: String?
    public let expected_days: Double
    public let drift_days: Double
    public let last_contact_at: Date?

    public init(email: String, display_name: String?, expected_days: Double, drift_days: Double, last_contact_at: Date?) {
        self.email = email
        self.display_name = display_name
        self.expected_days = expected_days
        self.drift_days = drift_days
        self.last_contact_at = last_contact_at
    }
}

public struct MxrCadenceWatchEntry: Codable, Sendable, Identifiable, Hashable {
    public var id: String { "\(account_id):\(email)" }
    public let account_id: String
    public let email: String
    public let expected_days: Double?
    public let note: String?
    public let added_at: Date

    public init(account_id: String, email: String, expected_days: Double?, note: String?, added_at: Date) {
        self.account_id = account_id
        self.email = email
        self.expected_days = expected_days
        self.note = note
        self.added_at = added_at
    }
}

public struct MxrSenderSubscription: Codable, Sendable, Identifiable, Hashable {
    public var id: String { "\(account_id):\(sender_email)" }
    public let account_id: String
    public let sender_email: String
    public let sender_name: String?
    public let message_count: Int64
    public let opened_count: Int64?
    public let archived_unread_count: Int64?
    public let latest_message_id: String
    public let latest_subject: String
    public let latest_date: Date

    public init(
        account_id: String,
        sender_email: String,
        sender_name: String?,
        message_count: Int64,
        opened_count: Int64?,
        archived_unread_count: Int64? = nil,
        latest_message_id: String,
        latest_subject: String,
        latest_date: Date
    ) {
        self.account_id = account_id
        self.sender_email = sender_email
        self.sender_name = sender_name
        self.message_count = message_count
        self.opened_count = opened_count
        self.archived_unread_count = archived_unread_count
        self.latest_message_id = latest_message_id
        self.latest_subject = latest_subject
        self.latest_date = latest_date
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decode(String.self, forKey: .account_id)
        sender_email = try c.decode(String.self, forKey: .sender_email)
        sender_name = try c.decodeIfPresent(String.self, forKey: .sender_name)
        message_count = try c.decodeIfPresent(Int64.self, forKey: .message_count) ?? 0
        opened_count = try c.decodeIfPresent(Int64.self, forKey: .opened_count)
        archived_unread_count = try c.decodeIfPresent(Int64.self, forKey: .archived_unread_count)
        latest_message_id = try c.decode(String.self, forKey: .latest_message_id)
        latest_subject = try c.decodeIfPresent(String.self, forKey: .latest_subject) ?? ""
        latest_date = try c.decode(Date.self, forKey: .latest_date)
    }

    public var openRate: Double? {
        guard let opened_count, message_count > 0 else { return nil }
        return min(Double(opened_count) / Double(message_count), 1)
    }

    public var displayName: String {
        if let name = sender_name?.trimmingCharacters(in: .whitespaces), !name.isEmpty { return name }
        return sender_email
    }
}

public struct MxrSearchGroup: Codable, Sendable, Identifiable, Hashable {
    public var id: String { key }
    public let key: String
    public let label: String
    public let count: Int64
    public let unread: Int64

    public init(key: String, label: String, count: Int64, unread: Int64) {
        self.key = key
        self.label = label
        self.count = count
        self.unread = unread
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        key = try c.decode(String.self, forKey: .key)
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        count = try c.decodeIfPresent(Int64.self, forKey: .count) ?? 0
        unread = try c.decodeIfPresent(Int64.self, forKey: .unread) ?? 0
    }
}

public struct MxrSearchGroups: Codable, Sendable {
    public let total: Int64
    public let groups: [MxrSearchGroup]

    public init(total: Int64, groups: [MxrSearchGroup]) {
        self.total = total
        self.groups = groups
    }
}
