import Foundation

public struct MxrSenderProfileEnvelope: Decodable, Sendable {
    public let profile: MxrSenderProfile?
}

public struct MxrSenderProfile: Decodable, Sendable, Equatable {
    public let account_id: String
    public let email: String
    public let display_name: String?
    public let first_seen_at: Date
    public let last_seen_at: Date
    public let last_inbound_at: Date?
    public let last_outbound_at: Date?
    public let total_inbound: UInt32
    public let total_outbound: UInt32
    public let replied_count: UInt32
    public let cadence_days_p50: Double?
    public let is_list_sender: Bool
    public let list_id: String?
    public let open_thread_count: UInt32
    public let inbound_storage_bytes: UInt64
    public let outbound_storage_bytes: UInt64
    public let attachment_count: UInt32
    public let attachment_bytes: UInt64
    public let unanswered_question: MxrSenderUnansweredQuestion?
    public let recent_messages: [MxrSenderEmailReference]
    public let relationship: MxrRelationshipProfile?

    enum CodingKeys: String, CodingKey {
        case account_id, email, display_name, first_seen_at, last_seen_at, last_inbound_at, last_outbound_at
        case total_inbound, total_outbound, replied_count, cadence_days_p50, is_list_sender, list_id
        case open_thread_count, inbound_storage_bytes, outbound_storage_bytes, attachment_count, attachment_bytes
        case unanswered_question, recent_messages, relationship
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decode(String.self, forKey: .account_id)
        email = try c.decode(String.self, forKey: .email)
        display_name = try c.decodeIfPresent(String.self, forKey: .display_name)
        first_seen_at = try c.decode(Date.self, forKey: .first_seen_at)
        last_seen_at = try c.decode(Date.self, forKey: .last_seen_at)
        last_inbound_at = try c.decodeIfPresent(Date.self, forKey: .last_inbound_at)
        last_outbound_at = try c.decodeIfPresent(Date.self, forKey: .last_outbound_at)
        total_inbound = try c.decodeIfPresent(UInt32.self, forKey: .total_inbound) ?? 0
        total_outbound = try c.decodeIfPresent(UInt32.self, forKey: .total_outbound) ?? 0
        replied_count = try c.decodeIfPresent(UInt32.self, forKey: .replied_count) ?? 0
        cadence_days_p50 = try c.decodeIfPresent(Double.self, forKey: .cadence_days_p50)
        is_list_sender = try c.decodeIfPresent(Bool.self, forKey: .is_list_sender) ?? false
        list_id = try c.decodeIfPresent(String.self, forKey: .list_id)
        open_thread_count = try c.decodeIfPresent(UInt32.self, forKey: .open_thread_count) ?? 0
        inbound_storage_bytes = try c.decodeIfPresent(UInt64.self, forKey: .inbound_storage_bytes) ?? 0
        outbound_storage_bytes = try c.decodeIfPresent(UInt64.self, forKey: .outbound_storage_bytes) ?? 0
        attachment_count = try c.decodeIfPresent(UInt32.self, forKey: .attachment_count) ?? 0
        attachment_bytes = try c.decodeIfPresent(UInt64.self, forKey: .attachment_bytes) ?? 0
        unanswered_question = try c.decodeIfPresent(MxrSenderUnansweredQuestion.self, forKey: .unanswered_question)
        recent_messages = try c.decodeIfPresent([MxrSenderEmailReference].self, forKey: .recent_messages) ?? []
        relationship = try c.decodeIfPresent(MxrRelationshipProfile.self, forKey: .relationship)
    }

    public var title: String {
        if let name = display_name?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty { return name }
        return email
    }

    public var totalMessages: UInt32 { total_inbound + total_outbound }

    public var replyRate: Double? {
        guard total_inbound > 0 else { return nil }
        return Double(replied_count) / Double(total_inbound)
    }

    public var cadenceText: String? {
        guard let days = cadence_days_p50, days > 0 else { return nil }
        if days < 1 { return "More than once a day" }
        if days < 1.5 { return "About daily" }
        if days < 10 { return "Every \(Int(days.rounded())) days" }
        let weeks = Int((days / 7).rounded())
        return weeks <= 1 ? "About weekly" : "Every \(weeks) weeks"
    }
}

public struct MxrSenderUnansweredQuestion: Decodable, Sendable, Equatable {
    public let message_id: String
    public let thread_id: String
    public let subject: String
    public let received_at: Date
    public let days_waiting: UInt32
}

public struct MxrSenderEmailReference: Decodable, Sendable, Equatable, Identifiable {
    public var id: String { message_id }
    public let message_id: String
    public let thread_id: String
    public let subject: String
    public let snippet: String
    public let from_name: String?
    public let from_email: String
    public let date: Date
    public let direction: String
    public let has_attachments: Bool

    enum CodingKeys: String, CodingKey {
        case message_id, thread_id, subject, snippet, from_name, from_email, date, direction, has_attachments
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        message_id = try c.decode(String.self, forKey: .message_id)
        thread_id = try c.decode(String.self, forKey: .thread_id)
        subject = try c.decodeIfPresent(String.self, forKey: .subject) ?? ""
        snippet = try c.decodeIfPresent(String.self, forKey: .snippet) ?? ""
        from_name = try c.decodeIfPresent(String.self, forKey: .from_name)
        from_email = try c.decodeIfPresent(String.self, forKey: .from_email) ?? ""
        date = try c.decode(Date.self, forKey: .date)
        direction = try c.decodeIfPresent(String.self, forKey: .direction) ?? "inbound"
        has_attachments = try c.decodeIfPresent(Bool.self, forKey: .has_attachments) ?? false
    }
}

public struct MxrRelationshipProfile: Decodable, Sendable, Equatable {
    public let summary: MxrRelationshipSummary?
    public let open_commitments: [MxrCommitment]
    public let drift: MxrRelationshipDrift?

    enum CodingKeys: String, CodingKey {
        case summary, open_commitments, drift
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        summary = try c.decodeIfPresent(MxrRelationshipSummary.self, forKey: .summary)
        open_commitments = try c.decodeIfPresent([MxrCommitment].self, forKey: .open_commitments) ?? []
        drift = try c.decodeIfPresent(MxrRelationshipDrift.self, forKey: .drift)
    }
}

public struct MxrRelationshipSummary: Decodable, Sendable, Equatable {
    public let text: String
    public let known_topics: [String]

    enum CodingKeys: String, CodingKey {
        case text, known_topics
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        text = try c.decodeIfPresent(String.self, forKey: .text) ?? ""
        known_topics = try c.decodeIfPresent([String].self, forKey: .known_topics) ?? []
    }
}

public struct MxrRelationshipDrift: Decodable, Sendable, Equatable {
    public let detected_at: Date
    public let reason: String
}

public struct MxrSubscriptionsEnvelope: Decodable, Sendable {
    public let subscriptions: [MxrSubscription]
}

public struct MxrSubscription: Decodable, Sendable, Equatable, Identifiable {
    public var id: String { "\(account_id):\(sender_email.lowercased())" }
    public let account_id: String
    public let sender_name: String?
    public let sender_email: String
    public let message_count: UInt32
    public let opened_count: UInt32?
    public let archived_unread_count: UInt32?
    public let latest_message_id: String
    public let latest_thread_id: String
    public let latest_subject: String
    public let latest_snippet: String
    public let latest_date: Date
    public let latest_has_attachments: Bool
    public let unread: Bool

    enum CodingKeys: String, CodingKey {
        case account_id, sender_name, sender_email, message_count, opened_count, archived_unread_count
        case latest_message_id, latest_thread_id, latest_subject, latest_snippet, latest_date
        case latest_has_attachments, unread
    }

    public init(
        account_id: String,
        sender_name: String?,
        sender_email: String,
        message_count: UInt32,
        opened_count: UInt32? = nil,
        archived_unread_count: UInt32? = nil,
        latest_message_id: String,
        latest_thread_id: String,
        latest_subject: String,
        latest_snippet: String,
        latest_date: Date,
        latest_has_attachments: Bool = false,
        unread: Bool = false
    ) {
        self.account_id = account_id
        self.sender_name = sender_name
        self.sender_email = sender_email
        self.message_count = message_count
        self.opened_count = opened_count
        self.archived_unread_count = archived_unread_count
        self.latest_message_id = latest_message_id
        self.latest_thread_id = latest_thread_id
        self.latest_subject = latest_subject
        self.latest_snippet = latest_snippet
        self.latest_date = latest_date
        self.latest_has_attachments = latest_has_attachments
        self.unread = unread
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decode(String.self, forKey: .account_id)
        sender_name = try c.decodeIfPresent(String.self, forKey: .sender_name)
        sender_email = try c.decode(String.self, forKey: .sender_email)
        message_count = try c.decodeIfPresent(UInt32.self, forKey: .message_count) ?? 0
        opened_count = try c.decodeIfPresent(UInt32.self, forKey: .opened_count)
        archived_unread_count = try c.decodeIfPresent(UInt32.self, forKey: .archived_unread_count)
        latest_message_id = try c.decode(String.self, forKey: .latest_message_id)
        latest_thread_id = try c.decode(String.self, forKey: .latest_thread_id)
        latest_subject = try c.decodeIfPresent(String.self, forKey: .latest_subject) ?? ""
        latest_snippet = try c.decodeIfPresent(String.self, forKey: .latest_snippet) ?? ""
        latest_date = try c.decode(Date.self, forKey: .latest_date)
        latest_has_attachments = try c.decodeIfPresent(Bool.self, forKey: .latest_has_attachments) ?? false
        unread = try c.decodeIfPresent(Bool.self, forKey: .unread) ?? false
    }

    public var displayName: String {
        if let name = sender_name?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty { return name }
        return sender_email
    }

    public var openRate: Double? {
        guard let opened_count, message_count > 0 else { return nil }
        return min(Double(opened_count) / Double(message_count), 1)
    }

    public var openRateText: String? {
        openRate.map { "\(Int(($0 * 100).rounded()))% read" }
    }
}

public enum MxrUnsubscribeMethod: Decodable, Sendable, Equatable {
    case none
    case oneClick(url: String)
    case httpLink(url: String)
    case mailto(address: String, subject: String?)
    case bodyLink(url: String)

    private struct URLPayload: Decodable { let url: String }
    private struct MailtoPayload: Decodable {
        let address: String
        let subject: String?
    }

    private enum Keys: String, CodingKey {
        case OneClick, HttpLink, Mailto, BodyLink
    }

    public init(from decoder: Decoder) throws {
        if let single = try? decoder.singleValueContainer(), let text = try? single.decode(String.self) {
            guard text == "None" else {
                throw DecodingError.dataCorruptedError(in: single, debugDescription: "Unknown unsubscribe method \(text)")
            }
            self = .none
            return
        }
        let c = try decoder.container(keyedBy: Keys.self)
        if let payload = try c.decodeIfPresent(URLPayload.self, forKey: .OneClick) {
            self = .oneClick(url: payload.url)
        } else if let payload = try c.decodeIfPresent(URLPayload.self, forKey: .HttpLink) {
            self = .httpLink(url: payload.url)
        } else if let payload = try c.decodeIfPresent(MailtoPayload.self, forKey: .Mailto) {
            self = .mailto(address: payload.address, subject: payload.subject)
        } else if let payload = try c.decodeIfPresent(URLPayload.self, forKey: .BodyLink) {
            self = .bodyLink(url: payload.url)
        } else {
            self = .none
        }
    }

    public var summary: String {
        switch self {
        case .none: "No unsubscribe link found. This only archives."
        case .oneClick: "One-tap unsubscribe."
        case .mailto(let address, _): "Sends an email to \(address)."
        case .httpLink, .bodyLink: "Opens the sender's unsubscribe page."
        }
    }

    public var opensPage: String? {
        switch self {
        case .httpLink(let url), .bodyLink(let url): url
        default: nil
        }
    }
}

public struct MxrUnsubscribePurgeResponse: Decodable, Sendable {
    public let ok: Bool
    public let result: MxrUnsubscribePurgeResult?
}

public struct MxrUnsubscribePurgeResult: Decodable, Sendable, Equatable {
    public let address: String
    public let account_id: String?
    public let dry_run: Bool
    public let method: MxrUnsubscribeMethod
    public let status: String
    public let message_count: UInt32
    public let archived_count: UInt32
    public let message_ids: [String]
    public let mutation_id: String?
    public let error: String?
    public let preview_token: String?
    public let open_url: String?

    enum CodingKeys: String, CodingKey {
        case address, account_id, dry_run, method, status, message_count, archived_count, message_ids
        case mutation_id, error, preview_token, open_url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        address = try c.decode(String.self, forKey: .address)
        account_id = try c.decodeIfPresent(String.self, forKey: .account_id)
        dry_run = try c.decodeIfPresent(Bool.self, forKey: .dry_run) ?? false
        method = (try? c.decode(MxrUnsubscribeMethod.self, forKey: .method)) ?? .none
        status = try c.decode(String.self, forKey: .status)
        message_count = try c.decodeIfPresent(UInt32.self, forKey: .message_count) ?? 0
        archived_count = try c.decodeIfPresent(UInt32.self, forKey: .archived_count) ?? 0
        message_ids = try c.decodeIfPresent([String].self, forKey: .message_ids) ?? []
        mutation_id = try c.decodeIfPresent(String.self, forKey: .mutation_id)
        error = try c.decodeIfPresent(String.self, forKey: .error)
        preview_token = try c.decodeIfPresent(String.self, forKey: .preview_token)
        open_url = try c.decodeIfPresent(String.self, forKey: .open_url)
    }

    public init(
        address: String,
        account_id: String?,
        dry_run: Bool,
        method: MxrUnsubscribeMethod,
        status: String,
        message_count: UInt32,
        archived_count: UInt32,
        message_ids: [String],
        mutation_id: String?,
        error: String? = nil,
        preview_token: String? = nil,
        open_url: String? = nil
    ) {
        self.address = address
        self.account_id = account_id
        self.dry_run = dry_run
        self.method = method
        self.status = status
        self.message_count = message_count
        self.archived_count = archived_count
        self.message_ids = message_ids
        self.mutation_id = mutation_id
        self.error = error
        self.preview_token = preview_token
        self.open_url = open_url
    }

    public static let openedPageStatus = "open_page"

    public var handsPageToDevice: Bool {
        hasMethod && method.opensPage != nil && open_url != nil
    }

    public var pageToOpen: URL? {
        guard status == Self.openedPageStatus,
              let open_url,
              let url = URL(string: open_url),
              let scheme = url.scheme?.lowercased(),
              scheme == "https" || scheme == "http" else { return nil }
        return url
    }

    public var footprintLine: String {
        switch message_count {
        case 0: "No mail from this sender."
        case 1: "1 email from this sender."
        default: "\(message_count) emails from this sender."
        }
    }

    public func openedOnPhone(archived: MxrMutationResult?) -> MxrUnsubscribePurgeResult {
        MxrUnsubscribePurgeResult(
            address: address,
            account_id: account_id,
            dry_run: false,
            method: method,
            status: Self.openedPageStatus,
            message_count: message_count,
            archived_count: archived?.succeeded ?? 0,
            message_ids: message_ids,
            mutation_id: archived?.mutation_id
        )
    }

    public var hasMethod: Bool { method != .none && status != "no_method" }
}

public enum MxrSubscriptionSort: String, CaseIterable, Sendable {
    case volume
    case leastOpened
    case recent
    case name

    public var title: String {
        switch self {
        case .volume: "Volume"
        case .leastOpened: "Least read"
        case .recent: "Recent"
        case .name: "Name"
        }
    }

    public func sorted(_ items: [MxrSubscription]) -> [MxrSubscription] {
        switch self {
        case .leastOpened:
            items.sorted { a, b in
                switch (a.openRate, b.openRate) {
                case let (left?, right?) where left != right:
                    return left < right
                case (nil, .some):
                    return false
                case (.some, nil):
                    return true
                default:
                    if a.archived_unread_count != b.archived_unread_count {
                        return (a.archived_unread_count ?? 0) > (b.archived_unread_count ?? 0)
                    }
                    return a.message_count > b.message_count
                }
            }
        case .volume:
            items.sorted {
                $0.message_count != $1.message_count ? $0.message_count > $1.message_count : $0.latest_date > $1.latest_date
            }
        case .recent:
            items.sorted { $0.latest_date > $1.latest_date }
        case .name:
            items.sorted { $0.displayName.localizedCaseInsensitiveCompare($1.displayName) == .orderedAscending }
        }
    }
}
