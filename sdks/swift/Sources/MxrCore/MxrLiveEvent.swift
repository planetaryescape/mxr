import Foundation

public struct MxrLiveEvent: Codable, Sendable, Equatable {
    public let event: String
    public let operation: String?
    public let boot_id: String?
    public let deadline_at: Date?
    public let account_id: String?
    public let message_id: String?
    public let draft_id: String?
    public let total: UInt32?
    public let skipped: UInt64?
    public let rawFields: [String: MxrJSONValue]

    enum CodingKeys: String, CodingKey {
        case event, operation, boot_id, deadline_at, account_id, message_id, draft_id, total, skipped
    }

    public init(
        event: String,
        operation: String? = nil,
        boot_id: String? = nil,
        deadline_at: Date? = nil,
        account_id: String? = nil,
        message_id: String? = nil,
        draft_id: String? = nil,
        total: UInt32? = nil,
        skipped: UInt64? = nil,
        rawFields: [String: MxrJSONValue] = [:]
    ) {
        self.event = event
        self.operation = operation
        self.boot_id = boot_id
        self.deadline_at = deadline_at
        self.account_id = account_id
        self.message_id = message_id
        self.draft_id = draft_id
        self.total = total
        self.skipped = skipped
        self.rawFields = rawFields
    }

    public init(from decoder: Decoder) throws {
        var rawObject = (try? MxrJSONValue(from: decoder).objectValue) ?? [:]
        rawObject.removeValue(forKey: "type")
        let container = try decoder.container(keyedBy: CodingKeys.self)
        event = try container.decodeIfPresent(String.self, forKey: .event) ?? "Unknown"
        operation = try container.decodeIfPresent(String.self, forKey: .operation)
        boot_id = try container.decodeIfPresent(String.self, forKey: .boot_id)
        deadline_at = try container.decodeIfPresent(Date.self, forKey: .deadline_at)
        account_id = try container.decodeIfPresent(String.self, forKey: .account_id)
        message_id = try container.decodeIfPresent(String.self, forKey: .message_id)
        draft_id = try container.decodeIfPresent(String.self, forKey: .draft_id)
        total = try container.decodeIfPresent(UInt32.self, forKey: .total)
        skipped = try container.decodeIfPresent(UInt64.self, forKey: .skipped)
        rawFields = rawObject
    }

    public func mergedWireFields() -> [String: MxrJSONValue] {
        var fields = rawFields
        fields.removeValue(forKey: "type")
        fields["event"] = .string(event)
        if let operation { fields["operation"] = .string(operation) }
        if let boot_id { fields["boot_id"] = .string(boot_id) }
        if let deadline_at {
            let formatter = ISO8601DateFormatter()
            formatter.formatOptions = [.withInternetDateTime]
            fields["deadline_at"] = .string(formatter.string(from: deadline_at))
        }
        if let account_id { fields["account_id"] = .string(account_id) }
        if let message_id { fields["message_id"] = .string(message_id) }
        if let draft_id { fields["draft_id"] = .string(draft_id) }
        if let total { fields["total"] = .integer(Int64(total)) }
        if let skipped { fields["skipped"] = .integer(Int64(skipped)) }
        return fields
    }

    public func encode(to encoder: Encoder) throws {
        var single = encoder.singleValueContainer()
        try single.encode(mergedWireFields())
    }

    public var isKnownEvent: Bool {
        switch event {
        case "ServerStopping",
            "SyncCompleted",
            "SyncError",
            "NewMessages",
            "PeopleAndTodosArrived",
            "MessageUnsnoozed",
            "ImportantBreakthrough",
            "ReminderTriggered",
            "LabelCountsUpdated",
            "DraftSyncUpdated",
            "OperationStarted",
            "OperationProgress",
            "OperationCompleted",
            "OperationFailed",
            "OperationCancelled",
            "MutationReconciliationFailed",
            "EventsLagged",
            "ThreadGistReady",
            "ReplyLaterReturned",
            "AssistantUpdated",
            "ModesChanged",
            "AccountAddressesChanged",
            "ContactsRefreshed",
            "MailChanged":
            return true
        default:
            return false
        }
    }

    public func decodePayload<T: Decodable>(_ type: T.Type, using decoder: JSONDecoder = MxrJSON.makeDecoder()) throws -> T {
        let data = try MxrJSON.makeEncoder().encode(mergedWireFields())
        return try decoder.decode(type, from: data)
    }
}

public struct MxrSequencedLiveEvent: Codable, Sendable, Equatable {
    public let seq: UInt64
    public let cursor: String
    public let event: MxrLiveEvent

    public init(seq: UInt64, cursor: String, event: MxrLiveEvent) {
        self.seq = seq
        self.cursor = cursor
        self.event = event
    }
}

public struct MxrLiveChangesResponse: Codable, Sendable, Equatable {
    public let cursor: String
    public let boot_id: String
    public let events: [MxrSequencedLiveEvent]
    public let reset_required: Bool
    public let has_more: Bool

    public init(
        cursor: String,
        boot_id: String,
        events: [MxrSequencedLiveEvent],
        reset_required: Bool,
        has_more: Bool
    ) {
        self.cursor = cursor
        self.boot_id = boot_id
        self.events = events
        self.reset_required = reset_required
        self.has_more = has_more
    }
}

public enum MxrStreamEvent: Sendable, Equatable {
    case connected
    case workspace(MxrWorkspaceIdentity)
    case event(cursor: String?, event: MxrLiveEvent)
    case lagged(skipped: UInt64)
    case resetRequired(cursor: String?, reason: String?)
    case selectionChanged
    case disconnected(MxrError?)
}
