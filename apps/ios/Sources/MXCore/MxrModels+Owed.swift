import Foundation

public struct MxrDeskLane: Codable, Sendable {
    public let rows: [MxrDeskRow]
    public let total: UInt32

    public init(rows: [MxrDeskRow] = [], total: UInt32? = nil) {
        self.rows = rows
        self.total = total ?? UInt32(rows.count)
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        rows = try c.decodeIfPresent([MxrDeskRow].self, forKey: .rows) ?? []
        total = try c.decodeIfPresent(UInt32.self, forKey: .total) ?? UInt32(rows.count)
    }
}

public struct MxrDeskData: Codable, Sendable {
    public let account_id: String?
    public let owed: MxrDeskLane
    public let due: MxrDeskLane
    public let waiting: MxrDeskLane
    public let people_new: MxrDeskLane
    public let people: MxrPeopleSplit
    public let generated_at: Date

    public init(
        account_id: String? = nil,
        owed: MxrDeskLane = MxrDeskLane(),
        due: MxrDeskLane = MxrDeskLane(),
        waiting: MxrDeskLane = MxrDeskLane(),
        people_new: MxrDeskLane = MxrDeskLane(),
        people: MxrPeopleSplit = MxrPeopleSplit(),
        generated_at: Date = .now
    ) {
        self.account_id = account_id
        self.owed = owed
        self.due = due
        self.waiting = waiting
        self.people_new = people_new
        self.people = people
        self.generated_at = generated_at
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decodeIfPresent(String.self, forKey: .account_id)
        owed = try c.decodeIfPresent(MxrDeskLane.self, forKey: .owed) ?? MxrDeskLane()
        due = try c.decodeIfPresent(MxrDeskLane.self, forKey: .due) ?? MxrDeskLane()
        waiting = try c.decodeIfPresent(MxrDeskLane.self, forKey: .waiting) ?? MxrDeskLane()
        people_new = try c.decodeIfPresent(MxrDeskLane.self, forKey: .people_new) ?? MxrDeskLane()
        people = try c.decodeIfPresent(MxrPeopleSplit.self, forKey: .people) ?? MxrPeopleSplit()
        generated_at = try c.decodeIfPresent(Date.self, forKey: .generated_at) ?? .now
    }
}

public struct MxrDeskDoneItem: Codable, Sendable, Equatable {
    public let thread_id: String
    public let lane: String?
    public let commitment_id: String?

    public init(thread_id: String, lane: String?, commitment_id: String? = nil) {
        self.thread_id = thread_id
        self.lane = lane
        self.commitment_id = commitment_id
    }

    public init(row: MxrDeskRow) {
        self.init(thread_id: row.thread_id, lane: row.lane, commitment_id: row.commitment_id)
    }
}

public struct MxrDeskDoneOutcome: Codable, Sendable {
    public let thread_id: String
    public let lane: String
    public let archived: UInt32
    public let dismissed: Bool
    public let error: String?

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        thread_id = try c.decode(String.self, forKey: .thread_id)
        lane = try c.decodeIfPresent(String.self, forKey: .lane) ?? "owed"
        archived = try c.decodeIfPresent(UInt32.self, forKey: .archived) ?? 0
        dismissed = try c.decodeIfPresent(Bool.self, forKey: .dismissed) ?? false
        error = try c.decodeIfPresent(String.self, forKey: .error)
    }
}

public struct MxrDeskDoneResult: Codable, Sendable {
    public let items: [MxrDeskDoneOutcome]
    public let dry_run: Bool
    public let mutation_id: String?
    public let undo_unavailable: Bool

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        items = try c.decodeIfPresent([MxrDeskDoneOutcome].self, forKey: .items) ?? []
        dry_run = try c.decodeIfPresent(Bool.self, forKey: .dry_run) ?? false
        mutation_id = try c.decodeIfPresent(String.self, forKey: .mutation_id)
        undo_unavailable = try c.decodeIfPresent(Bool.self, forKey: .undo_unavailable) ?? false
    }

    public var failures: [MxrDeskDoneOutcome] { items.filter { $0.error != nil } }
}

public struct MxrThreadsDeferred: Codable, Sendable {
    public let until: Date
    public let dry_run: Bool
    public let mutation_id: String?

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        until = try c.decode(Date.self, forKey: .until)
        dry_run = try c.decodeIfPresent(Bool.self, forKey: .dry_run) ?? false
        mutation_id = try c.decodeIfPresent(String.self, forKey: .mutation_id)
    }
}

public struct MxrReplyQueueSender: Codable, Sendable {
    public let name: String?
    public let email: String
}

public struct MxrReplyQueueMessage: Codable, Sendable, Identifiable {
    public let id: String
    public let thread_id: String
    public let account_id: String?
    public let subject: String
    public let snippet: String
    public let date: Date?
    public let from: MxrReplyQueueSender?

    public init(
        id: String,
        thread_id: String,
        account_id: String?,
        subject: String,
        snippet: String = "",
        date: Date? = nil,
        from: MxrReplyQueueSender?
    ) {
        self.id = id
        self.thread_id = thread_id
        self.account_id = account_id
        self.subject = subject
        self.snippet = snippet
        self.date = date
        self.from = from
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        thread_id = try c.decode(String.self, forKey: .thread_id)
        account_id = try c.decodeIfPresent(String.self, forKey: .account_id)
        subject = try c.decodeIfPresent(String.self, forKey: .subject) ?? ""
        snippet = try c.decodeIfPresent(String.self, forKey: .snippet) ?? ""
        date = try c.decodeIfPresent(Date.self, forKey: .date)
        from = try c.decodeIfPresent(MxrReplyQueueSender.self, forKey: .from)
    }

    public var senderName: String {
        if let name = from?.name?.trimmingCharacters(in: .whitespaces), !name.isEmpty { return name }
        if let email = from?.email, !email.isEmpty { return email }
        return "Unknown sender"
    }
}

public struct MxrReplyQueueEnvelope: Codable, Sendable {
    public let messages: [MxrReplyQueueMessage]
}
