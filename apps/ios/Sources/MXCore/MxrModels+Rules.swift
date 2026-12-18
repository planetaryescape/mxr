import Foundation

public struct MxrRuleSummary: Decodable, Sendable, Identifiable, Equatable {
    public let id: String
    public let account_id: String?
    public let name: String
    public let enabled: Bool
    public let priority: Int
    public let condition: String?
    public let action: String?
    public let last_fired_at: String?
    public let fire_count: Int

    enum CodingKeys: String, CodingKey {
        case id, account_id, name, enabled, priority, condition, action, last_fired_at, fire_count
    }

    public init(
        id: String,
        account_id: String? = nil,
        name: String,
        enabled: Bool = true,
        priority: Int = 100,
        condition: String?,
        action: String?,
        last_fired_at: String? = nil,
        fire_count: Int = 0
    ) {
        self.id = id
        self.account_id = account_id
        self.name = name
        self.enabled = enabled
        self.priority = priority
        self.condition = condition
        self.action = action
        self.last_fired_at = last_fired_at
        self.fire_count = fire_count
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        account_id = try c.decodeIfPresent(String.self, forKey: .account_id)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? id
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
        priority = try c.decodeIfPresent(Int.self, forKey: .priority) ?? 100
        condition = try c.decodeIfPresent(String.self, forKey: .condition)
        action = try c.decodeIfPresent(String.self, forKey: .action)
        last_fired_at = try c.decodeIfPresent(String.self, forKey: .last_fired_at)
        fire_count = try c.decodeIfPresent(Int.self, forKey: .fire_count) ?? 0
    }

    public var lastFiredDate: Date? { last_fired_at.flatMap(MXDate.parseISO8601) }

    public func runSummary(now: Date = .now) -> String {
        guard fire_count > 0, let lastFiredDate else { return "Never ran" }
        let matches = fire_count == 1 ? "1 match" : "\(fire_count) matches"
        return "Ran \(MXDate.relativeShort(lastFiredDate, now: now)) · \(matches)"
    }

    public var form: MxrRuleForm? {
        guard let condition, let action,
              !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !condition.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !action.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else { return nil }
        return MxrRuleForm(
            account_id: account_id,
            id: id,
            name: name,
            condition: condition,
            action: action,
            priority: priority,
            enabled: enabled
        )
    }
}

public struct MxrRulesEnvelope: Decodable, Sendable {
    public let rules: [MxrRuleSummary]
}

public struct MxrRuleForm: Codable, Sendable, Equatable, Hashable {
    public var account_id: String?
    public var id: String?
    public var name: String
    public var condition: String
    public var action: String
    public var priority: Int
    public var enabled: Bool

    enum CodingKeys: String, CodingKey { case account_id, id, name, condition, action, priority, enabled }

    public init(
        account_id: String? = nil,
        id: String? = nil,
        name: String = "",
        condition: String = "",
        action: String = "",
        priority: Int = 100,
        enabled: Bool = true
    ) {
        self.account_id = account_id
        self.id = id
        self.name = name
        self.condition = condition
        self.action = action
        self.priority = priority
        self.enabled = enabled
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decodeIfPresent(String.self, forKey: .account_id)
        id = try c.decodeIfPresent(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        condition = try c.decode(String.self, forKey: .condition)
        action = try c.decode(String.self, forKey: .action)
        priority = try c.decode(Int.self, forKey: .priority)
        enabled = try c.decode(Bool.self, forKey: .enabled)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(account_id, forKey: .account_id)
        try c.encode(id, forKey: .id)
        try c.encode(name, forKey: .name)
        try c.encode(condition, forKey: .condition)
        try c.encode(action, forKey: .action)
        try c.encode(priority, forKey: .priority)
        try c.encode(enabled, forKey: .enabled)
    }
}

public struct MxrRuleFormEnvelope: Decodable, Sendable {
    public let form: MxrRuleForm
}

public struct MxrSavedRule: Decodable, Sendable {
    public let id: String
}

public struct MxrSavedRuleEnvelope: Decodable, Sendable {
    public let rule: MxrSavedRule
}

public struct MxrRuleHistoryEntry: Decodable, Sendable, Identifiable, Equatable {
    public let rule_id: String
    public let rule_name: String
    public let message_id: String
    public let actions_applied: [String]
    public let timestamp: String
    public let success: Bool
    public let error: String?

    public var id: String { "\(timestamp)-\(message_id)" }

    enum CodingKeys: String, CodingKey { case rule_id, rule_name, message_id, actions_applied, timestamp, success, error }

    public init(
        rule_id: String,
        rule_name: String,
        message_id: String,
        actions_applied: [String],
        timestamp: String,
        success: Bool,
        error: String? = nil
    ) {
        self.rule_id = rule_id
        self.rule_name = rule_name
        self.message_id = message_id
        self.actions_applied = actions_applied
        self.timestamp = timestamp
        self.success = success
        self.error = error
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        rule_id = try c.decode(String.self, forKey: .rule_id)
        rule_name = try c.decode(String.self, forKey: .rule_name)
        message_id = try c.decode(String.self, forKey: .message_id)
        actions_applied = (try? c.decodeIfPresent([String].self, forKey: .actions_applied)) ?? []
        timestamp = try c.decode(String.self, forKey: .timestamp)
        success = try c.decode(Bool.self, forKey: .success)
        error = try c.decodeIfPresent(String.self, forKey: .error)
    }

    public var date: Date? { MxrJSON.parseDate(timestamp) }
}

public struct MxrRuleHistoryEnvelope: Decodable, Sendable {
    public let entries: [MxrRuleHistoryEntry]
}

public struct MxrRuleDryRunMatch: Decodable, Sendable, Equatable {
    public let message_id: String
    public let from: String
    public let subject: String
}

public struct MxrRuleDryRunResult: Decodable, Sendable {
    public let rule_id: String
    public let rule_name: String
    public let matches: [MxrRuleDryRunMatch]
}

public struct MxrRuleDryRunEnvelope: Decodable, Sendable {
    public let results: [MxrRuleDryRunResult]
}

public struct MxrRuleTreatmentMatch: Decodable, Sendable, Equatable {
    public let message_id: String
    public let from: String
    public let subject: String
    public let before: String
    public let after: String
    public let reason: String
    public let winner: String?
    public let treatment: String?
    public let blocked: Bool
}

public struct MxrRuleTreatmentSelection: Decodable, Sendable, Equatable {
    public let matches: [MxrRuleTreatmentMatch]
    public let complete: Bool
    public let scan_limit: Int
    public let unavailable: Int
    public let notice: String
}

public struct MxrRuleTreatmentPreview: Decodable, Sendable {
    public let token: String?
    public let applied: Bool
    public let rule_id: String?
    public let result: MxrRuleTreatmentSelection
}

public struct MxrRuleCategoryMatch: Decodable, Sendable, Equatable {
    public let message_id: String
    public let account_id: String
    public let from: String
    public let subject: String
    public let category_id: String
    public let category_name: String
    public let before: Bool
    public let after: Bool
    public let manual_decision: Bool?
    public let winner: String?
    public let reason: String
}

public struct MxrRuleCategoriesPreview: Decodable, Sendable {
    public let applied: Bool
    public let token: String?
    public let rule_id: String
    public let delete: Bool
    public let matches: [MxrRuleCategoryMatch]
    public let complete: Bool
    public let unavailable: Int
    public let notice: String
}

public struct MxrPersonalCategory: Decodable, Sendable, Identifiable, Equatable {
    public let id: String
    public let name: String
}

public struct MxrPersonalCategoriesEnvelope: Decodable, Sendable {
    public let categories: [MxrPersonalCategory]
}

public struct MxrRulePreviewMatch: Sendable, Identifiable, Equatable {
    public let messageID: String
    public let from: String
    public let subject: String
    public let categoryID: String?
    public let categoryName: String?
    public let before: String?
    public let after: String?
    public let reason: String?
    public let blocked: Bool

    public var id: String { "\(messageID)-\(categoryID ?? "rule")" }

    public init(
        messageID: String,
        from: String,
        subject: String,
        categoryID: String? = nil,
        categoryName: String? = nil,
        before: String? = nil,
        after: String? = nil,
        reason: String? = nil,
        blocked: Bool = false
    ) {
        self.messageID = messageID
        self.from = from
        self.subject = subject
        self.categoryID = categoryID
        self.categoryName = categoryName
        self.before = before
        self.after = after
        self.reason = reason
        self.blocked = blocked
    }
}

public struct MxrRulePreview: Sendable, Equatable {
    public let matches: [MxrRulePreviewMatch]
    public let token: String?
    public let ruleID: String?
    public let complete: Bool
    public let scanLimit: Int
    public let notice: String?

    public init(
        matches: [MxrRulePreviewMatch],
        token: String? = nil,
        ruleID: String? = nil,
        complete: Bool = true,
        scanLimit: Int = 0,
        notice: String? = nil
    ) {
        self.matches = matches
        self.token = token
        self.ruleID = ruleID
        self.complete = complete
        self.scanLimit = scanLimit
        self.notice = notice
    }

    public var messageIDs: [String] {
        var seen = Set<String>()
        return matches.map(\.messageID).filter { seen.insert($0).inserted }
    }

    public init(dryRun: MxrRuleDryRunEnvelope) {
        self.init(
            matches: dryRun.results.flatMap(\.matches).map {
                MxrRulePreviewMatch(messageID: $0.message_id, from: $0.from, subject: $0.subject)
            }
        )
    }

    public init(search: MxrSearchPage, limit: Int) {
        let rows = search.groups.flatMap(\.rows)
        let shown = Array(rows.prefix(limit))
        let hasMore = search.has_more || rows.count > shown.count
        self.init(
            matches: shown.map {
                MxrRulePreviewMatch(messageID: $0.id, from: $0.sender, subject: $0.subject)
            },
            complete: !hasMore,
            scanLimit: limit,
            notice: hasMore ? Self.partialNotice(shown: shown.count, total: Int(search.total)) : nil
        )
    }

    static func partialNotice(shown: Int, total: Int) -> String {
        let first = total > shown ? "Showing the first \(shown) of \(total)." : "Showing the first \(shown). More mail matches."
        return "\(first) Apply acts on these \(shown). Run it again for the rest."
    }

    public init(treatment: MxrRuleTreatmentPreview) {
        self.init(
            matches: treatment.result.matches.map {
                MxrRulePreviewMatch(
                    messageID: $0.message_id,
                    from: $0.from,
                    subject: $0.subject,
                    before: $0.before,
                    after: $0.after,
                    reason: $0.reason,
                    blocked: $0.blocked
                )
            },
            token: treatment.token,
            ruleID: treatment.rule_id,
            complete: treatment.result.complete,
            scanLimit: treatment.result.scan_limit,
            notice: treatment.result.notice
        )
    }

    public init(categories: MxrRuleCategoriesPreview) {
        self.init(
            matches: categories.matches.map {
                MxrRulePreviewMatch(
                    messageID: $0.message_id,
                    from: $0.from,
                    subject: $0.subject,
                    categoryID: $0.category_id,
                    categoryName: $0.category_name,
                    before: $0.before ? "Assigned" : "Unassigned",
                    after: $0.after ? "Assigned" : "Unassigned",
                    reason: $0.reason,
                    blocked: $0.manual_decision != nil
                )
            },
            token: categories.token,
            ruleID: categories.rule_id,
            complete: categories.complete,
            notice: categories.notice
        )
    }
}

public enum MxrRuleMailAction: Sendable, Equatable {
    case archive
    case trash
    case spam
    case star
    case read
    case unread
    case readAndArchive
    case labelAdd(String)
    case labelRemove(String)
    case move(String)
}

extension MxrRuleMailAction {
    public var title: String {
        switch self {
        case .archive: "Archive"
        case .trash: "Move to Trash"
        case .spam: "Mark as spam"
        case .star: "Star"
        case .read: "Mark read"
        case .unread: "Mark unread"
        case .readAndArchive: "Mark read and archive"
        case .labelAdd(let label): "Label \(label)"
        case .labelRemove(let label): "Remove label \(label)"
        case .move(let label): "Move to \(label)"
        }
    }
}

public enum MxrRuleActions {
    public static func parts(_ value: String) -> [String]? {
        if !value.drop(while: \.isWhitespace).hasPrefix("[") {
            return value.split(omittingEmptySubsequences: false) { $0 == "," || $0 == ";" }.map(String.init)
        }
        guard let data = value.data(using: .utf8),
              let parts = try? JSONDecoder().decode([String].self, from: data)
        else { return nil }
        return parts
    }

    public static func trimmedParts(_ value: String) -> [String] {
        (parts(value) ?? [])
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
    }

    public static func hasCategoryActions(_ value: String) -> Bool {
        trimmedParts(value).contains { isCategoryPart($0) }
    }

    public static func hasSortingTreatment(_ value: String) -> Bool {
        trimmedParts(value).contains { $0.lowercased().hasPrefix("treatment:") }
    }

    public static func chooseCategoryAction(_ value: String, categoryID: String) -> String {
        let selected = "add-category:\(categoryID)"
        guard let raw = parts(value) else { return value }
        var items = raw.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        if let index = items.firstIndex(where: { isCategoryPart($0) && categoryTarget($0) == categoryID }) {
            items[index] = selected
        } else {
            items.append(selected)
        }
        if value.drop(while: \.isWhitespace).hasPrefix("["),
           let data = try? JSONEncoder().encode(items),
           let json = String(data: data, encoding: .utf8) {
            return json
        }
        return items.joined(separator: ",")
    }

    public static func mailActions(_ value: String) -> [MxrRuleMailAction]? {
        let actions = trimmedParts(value).map(mailAction)
        if actions.isEmpty || actions.contains(where: { $0 == nil }) { return nil }
        return actions.compactMap { $0 }
    }

    public static func mailAction(_ value: String) -> MxrRuleMailAction? {
        let normalized = value.trimmingCharacters(in: .whitespacesAndNewlines)
        let lower = normalized.lowercased()
        switch lower {
        case "archive": return .archive
        case "trash": return .trash
        case "spam": return .spam
        case "star": return .star
        case "read", "mark-read", "mark_read": return .read
        case "unread", "mark-unread", "mark_unread": return .unread
        case "read-and-archive", "read_and_archive": return .readAndArchive
        default: break
        }
        if let label = suffix(after: ["add-label:", "label:"], in: normalized) { return .labelAdd(label) }
        if let label = suffix(after: ["remove-label:", "unlabel:"], in: normalized) { return .labelRemove(label) }
        if let label = suffix(after: ["move:"], in: normalized) { return .move(label) }
        return nil
    }

    public static func describe(_ action: String, categories: [MxrPersonalCategory] = []) -> String {
        let phrases = trimmedParts(action).map { describePart($0, categories: categories) }
        guard let first = phrases.first else { return "Does nothing yet" }
        let rest = phrases.dropFirst().map { $0.prefix(1).lowercased() + $0.dropFirst() }
        return ([first] + rest).joined(separator: ", ")
    }

    public static func describePart(_ part: String, categories: [MxrPersonalCategory] = []) -> String {
        let lower = part.lowercased()
        if lower.hasPrefix("treatment:") {
            let mode = String(part.dropFirst("treatment:".count)).trimmingCharacters(in: .whitespaces)
            return "Sort into \(modeName(mode))"
        }
        if lower.hasPrefix("add-category:") || lower.hasPrefix("remove-category:") {
            let target = categoryTarget(part)
            let name = categories.first { $0.id == target }?.name ?? target
            return lower.hasPrefix("add-category:") ? "Add to \(name)" : "Remove from \(name)"
        }
        if lower.hasPrefix("shell:") {
            return "Run a shell hook"
        }
        return mailAction(part)?.title ?? part
    }

    public static func modeName(_ mode: String) -> String {
        switch mode.lowercased() {
        case "messages", "people": return "People"
        case "updates", "notices": return "Updates"
        case "reading", "newsletters": return "Reading"
        default: return mode
        }
    }

    private static func isCategoryPart(_ part: String) -> Bool {
        let lower = part.trimmingCharacters(in: .whitespaces).lowercased()
        return lower.hasPrefix("add-category:") || lower.hasPrefix("remove-category:")
    }

    private static func categoryTarget(_ part: String) -> String {
        guard let colon = part.firstIndex(of: ":") else { return "" }
        return part[part.index(after: colon)...].trimmingCharacters(in: .whitespaces)
    }

    private static func suffix(after prefixes: [String], in text: String) -> String? {
        for prefix in prefixes where text.lowercased().hasPrefix(prefix) {
            let rest = text.dropFirst(prefix.count).trimmingCharacters(in: .whitespaces)
            return rest.isEmpty ? nil : rest
        }
        return nil
    }
}
