import Foundation

public indirect enum MxrLooseJSON: Codable, Sendable, Hashable {
    case string(String)
    case number(Double)
    case bool(Bool)
    case array([MxrLooseJSON])
    case object([String: MxrLooseJSON])
    case null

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
        } else if let value = try? c.decode([MxrLooseJSON].self) {
            self = .array(value)
        } else {
            self = .object(try c.decode([String: MxrLooseJSON].self))
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .string(let value): try c.encode(value)
        case .number(let value): try c.encode(value)
        case .bool(let value): try c.encode(value)
        case .array(let value): try c.encode(value)
        case .object(let value): try c.encode(value)
        case .null: try c.encodeNil()
        }
    }

    public var plainText: String {
        switch self {
        case .string(let value):
            return value
        case .number(let value):
            return value.rounded() == value ? String(Int64(value)) : String(value)
        case .bool(let value):
            return value ? "yes" : "no"
        case .array(let values):
            return values.map(\.plainText).joined(separator: ", ")
        case .object(let values):
            return values.keys.sorted().map { "\($0): \(values[$0]?.plainText ?? "")" }.joined(separator: ", ")
        case .null:
            return ""
        }
    }
}

public struct MxrActivityEntry: Codable, Sendable, Identifiable, Hashable {
    public let id: Int64
    public let ts: Int64
    public let account_id: String?
    public let source: String
    public let action: String
    public let target_kind: String?
    public let target_id: String?
    public let tier: String
    public let context: MxrLooseJSON?
    public let redacted: Bool
    public let mutation_id: String?

    public init(
        id: Int64,
        ts: Int64,
        account_id: String? = nil,
        source: String,
        action: String,
        target_kind: String? = nil,
        target_id: String? = nil,
        tier: String = "standard",
        context: MxrLooseJSON? = nil,
        redacted: Bool = false,
        mutation_id: String? = nil
    ) {
        self.id = id
        self.ts = ts
        self.account_id = account_id
        self.source = source
        self.action = action
        self.target_kind = target_kind
        self.target_id = target_id
        self.tier = tier
        self.context = context
        self.redacted = redacted
        self.mutation_id = mutation_id
    }

    public var date: Date { Date(timeIntervalSince1970: TimeInterval(ts) / 1000) }
}

public struct MxrActivityCursor: Codable, Sendable, Hashable {
    public let ts: Int64
    public let id: Int64

    public var queryValue: String { "\(ts),\(id)" }
}

public struct MxrActivityPage: Codable, Sendable {
    public let entries: [MxrActivityEntry]
    public let next_cursor: MxrActivityCursor?

    public init(entries: [MxrActivityEntry], next_cursor: MxrActivityCursor? = nil) {
        self.entries = entries
        self.next_cursor = next_cursor
    }
}

public struct MxrActivityCount: Codable, Sendable {
    public let count: Int64
}

public struct MxrActivityAffected: Codable, Sendable {
    public let count: Int64
    public let dry_run: Bool
}
