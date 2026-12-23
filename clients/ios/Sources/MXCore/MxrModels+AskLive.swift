import Foundation

public enum MxrAskProgress: Codable, Sendable, Hashable {
    case thinking(step: UInt32)
    case calling(tool: String, reason: String, title: String?)
    case writing(text: String)
    case summarizing

    enum CodingKeys: String, CodingKey { case kind, step, tool, reason, title, text }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try c.decode(String.self, forKey: .kind)
        switch kind {
        case "thinking":
            self = .thinking(step: (try c.decodeIfPresent(UInt32.self, forKey: .step)) ?? 1)
        case "calling":
            self = .calling(
                tool: (try c.decodeIfPresent(String.self, forKey: .tool)) ?? "",
                reason: (try c.decodeIfPresent(String.self, forKey: .reason)) ?? "",
                title: try c.decodeIfPresent(String.self, forKey: .title)
            )
        case "writing":
            self = .writing(text: (try c.decodeIfPresent(String.self, forKey: .text)) ?? "")
        case "summarizing":
            self = .summarizing
        default:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: c, debugDescription: "Unknown progress kind \(kind)")
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .thinking(let step):
            try c.encode("thinking", forKey: .kind)
            try c.encode(step, forKey: .step)
        case .calling(let tool, let reason, let title):
            try c.encode("calling", forKey: .kind)
            try c.encode(tool, forKey: .tool)
            try c.encode(reason, forKey: .reason)
            try c.encodeIfPresent(title, forKey: .title)
        case .writing(let text):
            try c.encode("writing", forKey: .kind)
            try c.encode(text, forKey: .text)
        case .summarizing:
            try c.encode("summarizing", forKey: .kind)
        }
    }

    public var isWriting: Bool {
        if case .writing = self { return true }
        return false
    }

    public var liveLine: String {
        switch self {
        case .calling(let tool, let reason, let title):
            if let title, !title.isEmpty { return title }
            if !reason.isEmpty { return reason }
            return MxrAskText.toolWords(tool)
        case .writing:
            return "Writing the answer"
        case .summarizing:
            return "Making room: summarising earlier messages"
        case .thinking(let step):
            return step > 1 ? "Deciding what to do next" : "Reading your request"
        }
    }
}

public struct MxrAskLiveEvent: Codable, Sendable, Hashable {
    public let conversation_id: String
    public let status: String
    public let progress: MxrAskProgress?

    enum CodingKeys: String, CodingKey { case conversation_id, status, progress }

    public init(conversation_id: String, status: String, progress: MxrAskProgress?) {
        self.conversation_id = conversation_id
        self.status = status
        self.progress = progress
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        conversation_id = try c.decode(String.self, forKey: .conversation_id)
        status = (try c.decodeIfPresent(String.self, forKey: .status)) ?? "running"
        progress = try? c.decodeIfPresent(MxrAskProgress.self, forKey: .progress)
    }

    public var isRunning: Bool { status == "running" }
}

public struct MxrAskLiveState: Sendable, Equatable {
    public var progress: MxrAskProgress?
    public var writing: String?
    public var startedAt: Date?

    public init(progress: MxrAskProgress? = nil, writing: String? = nil, startedAt: Date? = nil) {
        self.progress = progress
        self.writing = writing
        self.startedAt = startedAt
    }

    public func applying(_ event: MxrAskLiveEvent, now: Date = .now) -> MxrAskLiveState {
        guard event.isRunning else { return MxrAskLiveState() }
        let started = startedAt ?? now
        switch event.progress {
        case .writing(let text):
            return MxrAskLiveState(progress: progress, writing: text, startedAt: started)
        case .some(let next):
            return MxrAskLiveState(progress: next, writing: nil, startedAt: started)
        case .none:
            return MxrAskLiveState(progress: progress, writing: writing, startedAt: started)
        }
    }

    public static func needsRefetch(_ event: MxrAskLiveEvent) -> Bool {
        !(event.progress?.isWriting ?? false)
    }

    public var line: String {
        if writing != nil { return "Writing the answer" }
        return progress?.liveLine ?? "Reading your request"
    }
}

public struct MxrAskModelChoice: Codable, Sendable, Hashable, Identifiable {
    public let id: String
    public let label: String
    public let cloud: Bool
    public let sees: String?
    public let available: Bool
    public let unavailable_reason: String?

    enum CodingKeys: String, CodingKey { case id, label, cloud, sees, available, unavailable_reason }

    public init(id: String, label: String, cloud: Bool, sees: String? = nil, available: Bool = true, unavailable_reason: String? = nil) {
        self.id = id
        self.label = label
        self.cloud = cloud
        self.sees = sees
        self.available = available
        self.unavailable_reason = unavailable_reason
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        label = (try c.decodeIfPresent(String.self, forKey: .label)) ?? id
        cloud = (try c.decodeIfPresent(Bool.self, forKey: .cloud)) ?? false
        sees = try c.decodeIfPresent(String.self, forKey: .sees)
        available = (try c.decodeIfPresent(Bool.self, forKey: .available)) ?? false
        unavailable_reason = try c.decodeIfPresent(String.self, forKey: .unavailable_reason)
    }

    public var whereLine: String { cloud ? "Cloud" : "On the computer that runs mxr" }
}

public struct MxrAskModels: Codable, Sendable, Hashable {
    public let current: String?
    public let choices: [MxrAskModelChoice]

    public init(current: String?, choices: [MxrAskModelChoice]) {
        self.current = current
        self.choices = choices
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        current = try c.decodeIfPresent(String.self, forKey: .current)
        choices = (try c.decodeIfPresent([MxrAskModelChoice].self, forKey: .choices)) ?? []
    }

    enum CodingKeys: String, CodingKey { case current, choices }

    public var currentChoice: MxrAskModelChoice? {
        choices.first { $0.id == current }
    }
}

struct MxrAskModelsEnvelope: Decodable {
    let models: MxrAskModels
}

struct MxrAskModelChangeEnvelope: Decodable {
    struct Change: Decodable { let models: MxrAskModels }
    let change: Change
}

public struct MxrAskStepRows: Decodable, Sendable, Hashable {
    public let rows: [MxrAskReadoutRow]
    public let listed: UInt64
    public let total: UInt64?

    enum CodingKeys: String, CodingKey { case rows, listed, total }

    public init(rows: [MxrAskReadoutRow], listed: UInt64, total: UInt64?) {
        self.rows = rows
        self.listed = listed
        self.total = total
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        rows = (try c.decodeIfPresent([MxrAskReadoutRow].self, forKey: .rows)) ?? []
        listed = (try c.decodeIfPresent(UInt64.self, forKey: .listed)) ?? UInt64(rows.count)
        total = try c.decodeIfPresent(UInt64.self, forKey: .total)
    }

    public var unloaded: UInt64 {
        guard let total, total > listed else { return 0 }
        return total - listed
    }
}

public struct MxrThreadPreview: Decodable, Sendable, Hashable {
    public let thread_id: String
    public let subject: String
    public let sender_name: String?
    public let sender_email: String
    public let latest_at: Int64
    public let message_count: UInt32
    public let unread_count: UInt32
    public let snippet: String
    public let has_attachments: Bool

    enum CodingKeys: String, CodingKey {
        case thread_id, subject, sender_name, sender_email, latest_at, message_count, unread_count, snippet, has_attachments
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        thread_id = try c.decode(String.self, forKey: .thread_id)
        subject = (try c.decodeIfPresent(String.self, forKey: .subject)) ?? ""
        sender_name = try c.decodeIfPresent(String.self, forKey: .sender_name)
        sender_email = (try c.decodeIfPresent(String.self, forKey: .sender_email)) ?? ""
        latest_at = (try c.decodeIfPresent(Int64.self, forKey: .latest_at)) ?? 0
        message_count = (try c.decodeIfPresent(UInt32.self, forKey: .message_count)) ?? 0
        unread_count = (try c.decodeIfPresent(UInt32.self, forKey: .unread_count)) ?? 0
        snippet = (try c.decodeIfPresent(String.self, forKey: .snippet)) ?? ""
        has_attachments = (try c.decodeIfPresent(Bool.self, forKey: .has_attachments)) ?? false
    }

    public var senderLine: String {
        guard let sender_name, !sender_name.isEmpty else { return sender_email }
        return "\(sender_name) <\(sender_email)>"
    }

    public var latestDate: Date { Date(timeIntervalSince1970: TimeInterval(latest_at)) }
}

struct MxrThreadPreviewsEnvelope: Decodable {
    let previews: [MxrThreadPreview]
}

public struct MxrAskCitation: Sendable, Hashable, Identifiable {
    public let title: String
    public let target: MxrAskLinkTarget

    public var id: MxrAskLinkTarget { target }

    public init(title: String, target: MxrAskLinkTarget) {
        self.title = title
        self.target = target
    }
}

extension MxrAskText {
    public static func citations(in text: String, excluding rows: [MxrAskReadoutRow] = []) -> [MxrAskCitation] {
        let listed = Set(rows.compactMap { $0.link?.target })
        let attributed = markdown(text)
        var seen = Set<MxrAskLinkTarget>()
        var found: [MxrAskCitation] = []
        for (link, range) in attributed.runs[\.link] {
            guard let url = link, let target = linkTarget(url), !listed.contains(target), !seen.contains(target) else { continue }
            let title = String(attributed[range].characters).trimmingCharacters(in: .whitespacesAndNewlines)
            seen.insert(target)
            found.append(MxrAskCitation(title: title.isEmpty ? fallbackTitle(target) : title, target: target))
        }
        return found
    }

    static func fallbackTitle(_ target: MxrAskLinkTarget) -> String {
        switch target {
        case .thread: "Email"
        case .person: "Person"
        }
    }
}
