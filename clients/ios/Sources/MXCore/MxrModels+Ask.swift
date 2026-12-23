import Foundation

public enum MxrAskJSON: Codable, Sendable, Hashable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([MxrAskJSON])
    case object([String: MxrAskJSON])

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() {
            self = .null
        } else if let value = try? c.decode(Bool.self) {
            self = .bool(value)
        } else if let value = try? c.decode(Double.self) {
            self = .number(value)
        } else if let value = try? c.decode(String.self) {
            self = .string(value)
        } else if let value = try? c.decode([MxrAskJSON].self) {
            self = .array(value)
        } else if let value = try? c.decode([String: MxrAskJSON].self) {
            self = .object(value)
        } else {
            throw DecodingError.dataCorruptedError(in: c, debugDescription: "Unsupported JSON value")
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let value): try c.encode(value)
        case .number(let value): try c.encode(value)
        case .string(let value): try c.encode(value)
        case .array(let value): try c.encode(value)
        case .object(let value): try c.encode(value)
        }
    }

    public subscript(key: String) -> MxrAskJSON? {
        if case .object(let dict) = self { return dict[key] }
        return nil
    }

    public var objectValue: [String: MxrAskJSON]? {
        if case .object(let dict) = self { return dict }
        return nil
    }

    public var arrayValue: [MxrAskJSON]? {
        if case .array(let list) = self { return list }
        return nil
    }

    public var stringValue: String? {
        if case .string(let value) = self { return value }
        return nil
    }

    public var displayText: String {
        switch self {
        case .null: return ""
        case .bool(let value): return value ? "true" : "false"
        case .number(let value):
            if value.rounded() == value, abs(value) < 1e15 { return String(Int64(value)) }
            return String(value)
        case .string(let value): return value
        case .array, .object: return prettyPrinted
        }
    }

    public var prettyPrinted: String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        guard let data = try? encoder.encode(self), let text = String(data: data, encoding: .utf8) else { return "" }
        return text
    }
}

public struct MxrAskLink: Codable, Sendable, Hashable {
    public let kind: String
    public let thread_id: String?
    public let person_id: String?

    public init(kind: String, thread_id: String? = nil, person_id: String? = nil) {
        self.kind = kind
        self.thread_id = thread_id
        self.person_id = person_id
    }

    public var target: MxrAskLinkTarget? {
        switch kind {
        case "thread": return thread_id.map { .thread($0) }
        case "person": return person_id.map { .person($0) }
        default: return nil
        }
    }
}

public enum MxrAskLinkTarget: Sendable, Hashable {
    case thread(String)
    case person(String)
}

public struct MxrAskReadoutRow: Codable, Sendable, Hashable {
    public let title: String
    public let detail: String?
    public let link: MxrAskLink?
    public let sender: String?
    public let snippet: String?
    public let at: Int64?
    public let attachment: Bool
    public let unread: Bool
    public let account_id: String?

    enum CodingKeys: String, CodingKey {
        case title, detail, link, sender, snippet, at, attachment, unread, account_id
    }

    public init(
        title: String,
        detail: String? = nil,
        link: MxrAskLink? = nil,
        sender: String? = nil,
        snippet: String? = nil,
        at: Int64? = nil,
        attachment: Bool = false,
        unread: Bool = false,
        account_id: String? = nil
    ) {
        self.title = title
        self.detail = detail
        self.link = link
        self.sender = sender
        self.snippet = snippet
        self.at = at
        self.attachment = attachment
        self.unread = unread
        self.account_id = account_id
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        title = (try? c.decode(String.self, forKey: .title)) ?? ""
        detail = try c.decodeIfPresent(String.self, forKey: .detail)
        link = try? c.decodeIfPresent(MxrAskLink.self, forKey: .link)
        sender = try c.decodeIfPresent(String.self, forKey: .sender)
        snippet = try c.decodeIfPresent(String.self, forKey: .snippet)
        at = try c.decodeIfPresent(Int64.self, forKey: .at)
        attachment = (try c.decodeIfPresent(Bool.self, forKey: .attachment)) ?? false
        unread = (try c.decodeIfPresent(Bool.self, forKey: .unread)) ?? false
        account_id = try c.decodeIfPresent(String.self, forKey: .account_id)
    }

    public var atDate: Date? { at.map { Date(timeIntervalSince1970: TimeInterval($0)) } }

    public var secondaryLine: String? {
        if let sender, !sender.isEmpty {
            if let snippet, !snippet.isEmpty { return "\(sender) · \(snippet)" }
            return sender
        }
        if let detail, !detail.isEmpty { return detail }
        if let snippet, !snippet.isEmpty { return snippet }
        return nil
    }
}

public struct MxrAskFact: Codable, Sendable, Hashable {
    public let label: String
    public let value: String
}

public struct MxrAskReadout: Codable, Sendable, Hashable {
    public let total: UInt64?
    public let rows: [MxrAskReadoutRow]
    public let facts: [MxrAskFact]

    enum CodingKeys: String, CodingKey { case total, rows, facts }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        total = try c.decodeIfPresent(UInt64.self, forKey: .total)
        rows = (try c.decodeIfPresent([MxrAskReadoutRow].self, forKey: .rows)) ?? []
        facts = (try c.decodeIfPresent([MxrAskFact].self, forKey: .facts)) ?? []
    }
}

public struct MxrAskStepTitle: Codable, Sendable, Hashable {
    public let running: String
    public let done: String
}

public struct MxrAskItem: Codable, Sendable, Hashable, Identifiable {
    public let kind: String
    public let seq: Int64
    public let text: String
    public let created_at: Int64
    public let model: String?
    public let failed_call_ids: [String]
    public let rows: [MxrAskReadoutRow]
    public let call_id: String?
    public let tool: String?
    public let reason: String?
    public let arguments: MxrAskJSON?
    public let state: String?
    public let result: String?
    public let readout: MxrAskReadout?
    public let title: MxrAskStepTitle?

    public var id: String { "\(kind)-\(seq)-\(call_id ?? "")" }

    enum CodingKeys: String, CodingKey {
        case kind, seq, text, created_at, model, failed_call_ids, rows
        case call_id, tool, reason, arguments, state, result, readout, title
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        kind = try c.decode(String.self, forKey: .kind)
        seq = (try c.decodeIfPresent(Int64.self, forKey: .seq)) ?? 0
        text = (try c.decodeIfPresent(String.self, forKey: .text)) ?? ""
        created_at = (try c.decodeIfPresent(Int64.self, forKey: .created_at)) ?? 0
        model = try c.decodeIfPresent(String.self, forKey: .model)
        failed_call_ids = (try c.decodeIfPresent([String].self, forKey: .failed_call_ids)) ?? []
        rows = (try c.decodeIfPresent([MxrAskReadoutRow].self, forKey: .rows)) ?? []
        call_id = try c.decodeIfPresent(String.self, forKey: .call_id)
        tool = try c.decodeIfPresent(String.self, forKey: .tool)
        reason = try c.decodeIfPresent(String.self, forKey: .reason)
        arguments = try c.decodeIfPresent(MxrAskJSON.self, forKey: .arguments)
        state = try c.decodeIfPresent(String.self, forKey: .state)
        result = try c.decodeIfPresent(String.self, forKey: .result)
        readout = try? c.decodeIfPresent(MxrAskReadout.self, forKey: .readout)
        title = try? c.decodeIfPresent(MxrAskStepTitle.self, forKey: .title)
    }

    public var isToolCall: Bool { kind == "tool_call" }

    public var stepTitle: String {
        let words: String
        if let title {
            words = state == "running" ? title.running : title.done
        } else if tool == "ask_user" {
            let reasonText = (reason?.isEmpty == false ? reason : nil) ?? "Asked you a question"
            if let answered = MxrAskText.answeredWith(result) { return "\(reasonText): \(answered)" }
            return reasonText
        } else if let reason, !reason.isEmpty {
            words = reason
        } else {
            words = MxrAskText.toolWords(tool ?? "")
        }
        if tool == "ask_user", state == "answered", let answered = MxrAskText.answeredWith(result) {
            return "\(words): \(answered)"
        }
        return words
    }

    public var undoMutationID: String? {
        guard state == "approved" || state == "auto_approved" else { return nil }
        return MxrAskText.mutationID(in: result)
    }
}

public struct MxrAskQuestionOption: Codable, Sendable, Hashable {
    public let label: String
    public let description: String?
}

public struct MxrAskQuestion: Codable, Sendable, Hashable {
    public let question: String
    public let header: String?
    public let options: [MxrAskQuestionOption]
    public let multi_select: Bool
    public let allow_other: Bool

    enum CodingKeys: String, CodingKey { case question, header, options, multi_select, allow_other }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        question = (try c.decodeIfPresent(String.self, forKey: .question)) ?? ""
        header = try c.decodeIfPresent(String.self, forKey: .header)
        options = (try c.decodeIfPresent([MxrAskQuestionOption].self, forKey: .options)) ?? []
        multi_select = (try c.decodeIfPresent(Bool.self, forKey: .multi_select)) ?? false
        allow_other = (try c.decodeIfPresent(Bool.self, forKey: .allow_other)) ?? false
    }
}

public struct MxrAskPending: Codable, Sendable, Hashable, Identifiable {
    public let kind: String
    public let call_id: String
    public let tool: String?
    public let arguments: MxrAskJSON?
    public let reason: String
    public let title: String?
    public let warning: String?
    public let preview: MxrAskJSON?
    public let preview_error: String?
    public let questions: [MxrAskQuestion]

    public var id: String { call_id }

    enum CodingKeys: String, CodingKey {
        case kind, call_id, tool, arguments, reason, title, warning, preview, preview_error, questions
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        kind = try c.decode(String.self, forKey: .kind)
        call_id = try c.decode(String.self, forKey: .call_id)
        tool = try c.decodeIfPresent(String.self, forKey: .tool)
        arguments = try c.decodeIfPresent(MxrAskJSON.self, forKey: .arguments)
        reason = (try c.decodeIfPresent(String.self, forKey: .reason)) ?? ""
        title = try c.decodeIfPresent(String.self, forKey: .title)
        warning = try c.decodeIfPresent(String.self, forKey: .warning)
        preview = try c.decodeIfPresent(MxrAskJSON.self, forKey: .preview)
        preview_error = try c.decodeIfPresent(String.self, forKey: .preview_error)
        questions = (try c.decodeIfPresent([MxrAskQuestion].self, forKey: .questions)) ?? []
    }

    public var isApproval: Bool { kind == "approval" }
    public var isQuestion: Bool { kind == "question" }

    public var displayTitle: String {
        if let title, !title.isEmpty { return title }
        return "Change waiting for you"
    }

    public var displayWarning: String? {
        if let warning, !warning.isEmpty { return warning }
        return MxrAskText.irreversibleWarning(tool: tool ?? "", arguments: arguments)
    }
}

public struct MxrAskConversation: Codable, Sendable, Hashable, Identifiable {
    public let id: String
    public let title: String
    public let status: String
    public let last_outcome: String?
    public let last_error: String?
    public let last_error_detail: String?
    public let created_at: Int64
    public let updated_at: Int64
    public let auto_approve: Bool
    public let items: [MxrAskItem]
    public let pending: [MxrAskPending]

    enum CodingKeys: String, CodingKey {
        case id, title, status, last_outcome, last_error, last_error_detail
        case created_at, updated_at, auto_approve, items, pending
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        title = (try c.decodeIfPresent(String.self, forKey: .title)) ?? ""
        status = (try c.decodeIfPresent(String.self, forKey: .status)) ?? "idle"
        last_outcome = try c.decodeIfPresent(String.self, forKey: .last_outcome)
        last_error = try c.decodeIfPresent(String.self, forKey: .last_error)
        last_error_detail = try c.decodeIfPresent(String.self, forKey: .last_error_detail)
        created_at = (try c.decodeIfPresent(Int64.self, forKey: .created_at)) ?? 0
        updated_at = (try c.decodeIfPresent(Int64.self, forKey: .updated_at)) ?? 0
        auto_approve = (try c.decodeIfPresent(Bool.self, forKey: .auto_approve)) ?? false
        items = (try c.decodeIfPresent([MxrAskItem].self, forKey: .items)) ?? []
        pending = (try c.decodeIfPresent([MxrAskPending].self, forKey: .pending)) ?? []
    }

    public var isRunning: Bool { status == "running" }
    public var isAwaitingUser: Bool { status == "awaiting_user" }
    public var activePending: [MxrAskPending] { isAwaitingUser ? pending : [] }

    public func stepTitle(forCallID callID: String) -> String? {
        items.first { $0.call_id == callID }?.stepTitle
    }

    public var outcomeNotice: MxrAskOutcomeNotice? {
        guard status == "idle", let outcome = last_outcome else { return nil }
        switch outcome {
        case "failed":
            let message = (last_error?.isEmpty == false ? last_error : nil) ?? "That didn't finish. Send your message again."
            return MxrAskOutcomeNotice(kind: .failed, message: message, detail: last_error_detail)
        case "step_limit":
            return MxrAskOutcomeNotice(kind: .stepLimit, message: "Stopped after many steps.", detail: nil)
        case "cancelled":
            return MxrAskOutcomeNotice(kind: .cancelled, message: "Stopped.", detail: nil)
        case "interrupted":
            return MxrAskOutcomeNotice(kind: .interrupted, message: "mxr restarted during this. Send a message to carry on.", detail: nil)
        default:
            return nil
        }
    }
}

public struct MxrAskOutcomeNotice: Sendable, Hashable {
    public enum Kind: Sendable, Hashable {
        case failed
        case stepLimit
        case cancelled
        case interrupted
    }

    public let kind: Kind
    public let message: String
    public let detail: String?
}

public struct MxrAskConversationSummary: Codable, Sendable, Hashable, Identifiable {
    public let id: String
    public let title: String
    public let status: String
    public let last_outcome: String?
    public let created_at: Int64
    public let updated_at: Int64
    public let message_count: Int64
    public let pending_count: Int

    enum CodingKeys: String, CodingKey {
        case id, title, status, last_outcome, created_at, updated_at, message_count, pending_count
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        title = (try c.decodeIfPresent(String.self, forKey: .title)) ?? ""
        status = (try c.decodeIfPresent(String.self, forKey: .status)) ?? "idle"
        last_outcome = try c.decodeIfPresent(String.self, forKey: .last_outcome)
        created_at = (try c.decodeIfPresent(Int64.self, forKey: .created_at)) ?? 0
        updated_at = (try c.decodeIfPresent(Int64.self, forKey: .updated_at)) ?? 0
        message_count = (try c.decodeIfPresent(Int64.self, forKey: .message_count)) ?? 0
        pending_count = (try c.decodeIfPresent(Int.self, forKey: .pending_count)) ?? 0
    }

    public var statusLine: String {
        if pending_count > 0 { return "Waiting for you" }
        if status == "running" { return "Working" }
        return message_count == 1 ? "1 message" : "\(message_count) messages"
    }

    public var updatedDate: Date { Date(timeIntervalSince1970: TimeInterval(updated_at)) }
}

public struct MxrAskAvailability: Codable, Sendable, Hashable {
    public let available: Bool
    public let model: String?
    public let leaves_machine: Bool
    public let reason: String?

    enum CodingKeys: String, CodingKey { case available, model, leaves_machine, reason }

    public init(available: Bool, model: String? = nil, leaves_machine: Bool = false, reason: String? = nil) {
        self.available = available
        self.model = model
        self.leaves_machine = leaves_machine
        self.reason = reason
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        available = (try c.decodeIfPresent(Bool.self, forKey: .available)) ?? false
        model = try c.decodeIfPresent(String.self, forKey: .model)
        leaves_machine = (try c.decodeIfPresent(Bool.self, forKey: .leaves_machine)) ?? false
        reason = try c.decodeIfPresent(String.self, forKey: .reason)
    }
}

public struct MxrAskDeleteResult: Codable, Sendable, Hashable {
    public let conversation_id: String
    public let title: String
    public let message_count: Int64
    public let dry_run: Bool
    public let deleted: Bool
}

public struct MxrAskAnswer: Codable, Sendable, Hashable {
    public let selected: [String]
    public let other: String?

    public init(selected: [String], other: String? = nil) {
        self.selected = selected
        self.other = other
    }

    enum CodingKeys: String, CodingKey { case selected, other }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(selected, forKey: .selected)
        try c.encodeIfPresent(other, forKey: .other)
    }
}

public enum MxrAskDecision: Encodable, Sendable, Hashable {
    case approve(callID: String)
    case reject(callID: String, reason: String?)
    case answer(callID: String, answers: [MxrAskAnswer])

    enum CodingKeys: String, CodingKey { case call_id, decision, reason, answers }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .approve(let callID):
            try c.encode(callID, forKey: .call_id)
            try c.encode("approve", forKey: .decision)
        case .reject(let callID, let reason):
            try c.encode(callID, forKey: .call_id)
            try c.encode("reject", forKey: .decision)
            if let reason, !reason.isEmpty { try c.encode(reason, forKey: .reason) }
        case .answer(let callID, let answers):
            try c.encode(callID, forKey: .call_id)
            try c.encode("answer", forKey: .decision)
            try c.encode(answers, forKey: .answers)
        }
    }
}

struct MxrAskConversationEnvelope: Decodable {
    let conversation: MxrAskConversation
}

struct MxrAskConversationsEnvelope: Decodable {
    let conversations: [MxrAskConversationSummary]
}

struct MxrAskAvailabilityEnvelope: Decodable {
    let availability: MxrAskAvailability
}

struct MxrAskDeleteEnvelope: Decodable {
    let delete: MxrAskDeleteResult
}

public struct MxrAskPreviewMessage: Sendable, Hashable, Identifiable {
    public let id: String
    public let from: String
    public let subject: String
    public let date: String?
}

public struct MxrAskPreviewDraft: Sendable, Hashable {
    public let to: String
    public let subject: String
    public let body: String
}

public enum MxrAskPreviewSummary: Sendable, Hashable {
    case messages([MxrAskPreviewMessage])
    case draft(MxrAskPreviewDraft)
    case failed(String)
    case empty
}

public enum MxrAskText {
    public static let irreversibleTools: Set<String> = [
        "mxr_send_draft",
        "mxr_got_it",
        "mxr_delete_draft",
        "mxr_sorting_rule",
        "mxr_category_rule",
        "mxr_category_delete",
        "mxr_copy_draft_to_provider",
        "mxr_sync_draft_to_provider",
        "mxr_reading_item"
    ]

    public static let sendingTools: Set<String> = ["mxr_send_draft", "mxr_got_it"]

    public static func toolWords(_ tool: String) -> String {
        var words = tool
        if words.hasPrefix("mxr_") { words.removeFirst(4) }
        words = words.replacingOccurrences(of: "_", with: " ")
        guard let first = words.first else { return "A step" }
        return first.uppercased() + words.dropFirst()
    }

    public static func irreversibleWarning(tool: String, arguments: MxrAskJSON?) -> String? {
        let action = arguments?["action"]?.stringValue
        let trashOrSpam = tool == "mxr_mutate" && (action == "trash" || action == "spam")
        guard irreversibleTools.contains(tool) || trashOrSpam else { return nil }
        return sendingTools.contains(tool) ? "Sends an email. Can't be undone." : "Can't be undone."
    }

    public static func mutationID(in result: String?) -> String? {
        guard let result, let regex = try? NSRegularExpression(pattern: "\"mutation_id\"\\s*:\\s*\"([^\"]+)\"") else { return nil }
        let range = NSRange(result.startIndex..., in: result)
        guard let match = regex.firstMatch(in: result, range: range),
              let idRange = Range(match.range(at: 1), in: result) else { return nil }
        return String(result[idRange])
    }

    public static func answeredWith(_ result: String?) -> String? {
        guard let data = result?.data(using: .utf8),
              let parsed = try? JSONDecoder().decode(MxrAskJSON.self, from: data),
              let answers = parsed["answers"]?.arrayValue else { return nil }
        var parts: [String] = []
        for answer in answers {
            parts.append(contentsOf: (answer["selected"]?.arrayValue ?? []).compactMap(\.stringValue))
            if let other = answer["other"]?.stringValue, !other.isEmpty { parts.append(other) }
        }
        return parts.isEmpty ? nil : parts.joined(separator: ", ")
    }

    public static func strippedOption(_ label: String) -> (label: String, recommended: Bool) {
        let suffix = "(recommended)"
        let trimmed = label.trimmingCharacters(in: .whitespaces)
        guard trimmed.lowercased().hasSuffix(suffix) else { return (trimmed, false) }
        let base = trimmed.dropLast(suffix.count).trimmingCharacters(in: .whitespaces)
        return (base, true)
    }

    public static func orderedOptions(_ options: [MxrAskQuestionOption]) -> [(label: String, description: String?, recommended: Bool)] {
        let mapped = options.map { option -> (label: String, description: String?, recommended: Bool) in
            let stripped = strippedOption(option.label)
            return (stripped.label, option.description, stripped.recommended)
        }
        return mapped.filter(\.recommended) + mapped.filter { !$0.recommended }
    }

    public static func linkTarget(_ url: URL) -> MxrAskLinkTarget? {
        let raw = url.absoluteString
        guard raw.lowercased().hasPrefix("mxr:") else { return nil }
        var rest = String(raw.dropFirst(4))
        while rest.hasPrefix("/") { rest.removeFirst() }
        let parts = rest.split(separator: "/", maxSplits: 1).map(String.init)
        guard parts.count == 2 else { return nil }
        let id = parts[1].removingPercentEncoding ?? parts[1]
        guard !id.isEmpty else { return nil }
        switch parts[0].lowercased() {
        case "thread": return .thread(id)
        case "person": return .person(id)
        default: return nil
        }
    }

    public static func markdown(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            allowsExtendedAttributes: false,
            interpretedSyntax: .inlineOnlyPreservingWhitespace,
            failurePolicy: .returnPartiallyParsedIfPossible
        )
        guard var attributed = try? AttributedString(markdown: text, options: options) else {
            return AttributedString(text)
        }
        for run in attributed.runs {
            guard let link = run.link else { continue }
            let scheme = link.scheme?.lowercased() ?? ""
            if scheme == "mailto" || !(scheme == "http" || scheme == "https" || scheme == "mxr") {
                attributed[run.range].link = nil
            }
        }
        return attributed
    }

    public static func previewSummary(preview: MxrAskJSON?, previewError: String?) -> MxrAskPreviewSummary {
        if let preview {
            let messages = previewMessages(preview)
            if !messages.isEmpty { return .messages(messages) }
            if let draft = previewDraft(preview) { return .draft(draft) }
        }
        if let previewError, !previewError.isEmpty { return .failed(previewError) }
        return .empty
    }

    public static func previewMessages(_ preview: MxrAskJSON) -> [MxrAskPreviewMessage] {
        guard let list = findSubjectList(preview, depth: 0) else { return [] }
        return list.enumerated().map { index, item in
            let from = item["from"]
            let fromText = nonEmpty(from?["name"]?.stringValue)
                ?? nonEmpty(from?["email"]?.stringValue)
                ?? nonEmpty(from?.stringValue)
                ?? nonEmpty(item["sender"]?.stringValue)
                ?? ""
            let key = nonEmpty(item["id"]?.displayText) ?? nonEmpty(item["message_id"]?.displayText) ?? String(index)
            return MxrAskPreviewMessage(
                id: "\(index)-\(key)",
                from: fromText,
                subject: nonEmpty(item["subject"]?.displayText) ?? "(no subject)",
                date: item["date"]?.stringValue
            )
        }
    }

    public static func previewDraft(_ preview: MxrAskJSON) -> MxrAskPreviewDraft? {
        let draft = preview["draft"]?.objectValue ?? preview.objectValue ?? [:]
        guard draft["subject"] != nil || draft["body"] != nil else { return nil }
        let to: String
        if let list = draft["to"]?.arrayValue {
            to = list.map { entry in entry["email"]?.stringValue ?? entry.displayText }.joined(separator: ", ")
        } else {
            to = draft["to"]?.displayText ?? ""
        }
        let body = draft["body"]?.displayText ?? draft["body_markdown"]?.displayText ?? ""
        return MxrAskPreviewDraft(to: to, subject: draft["subject"]?.displayText ?? "", body: body)
    }

    private static func findSubjectList(_ value: MxrAskJSON, depth: Int) -> [MxrAskJSON]? {
        guard depth <= 4 else { return nil }
        switch value {
        case .array(let list):
            if !list.isEmpty, list.allSatisfy({ $0.objectValue?["subject"] != nil }) { return list }
            for item in list {
                if let found = findSubjectList(item, depth: depth + 1) { return found }
            }
            return nil
        case .object(let dict):
            for key in dict.keys.sorted() {
                if let child = dict[key], let found = findSubjectList(child, depth: depth + 1) { return found }
            }
            return nil
        default:
            return nil
        }
    }

    private static func nonEmpty(_ value: String?) -> String? {
        guard let value, !value.isEmpty else { return nil }
        return value
    }
}
