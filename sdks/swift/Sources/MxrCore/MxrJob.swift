import Foundation

public enum MxrJobStatus: String, Codable, Sendable, Equatable, Hashable {
    case queued
    case running
    case succeeded
    case failed

    public var isTerminal: Bool {
        self != .queued && self != .running
    }
}

public struct MxrJobProgress: Codable, Sendable, Equatable {
    public let total: UInt32
    public let completed: UInt32
    public let succeeded: UInt32
    public let skipped: UInt32
    public let failed: UInt32

    public init(
        total: UInt32,
        completed: UInt32,
        succeeded: UInt32,
        skipped: UInt32,
        failed: UInt32
    ) {
        self.total = total
        self.completed = completed
        self.succeeded = succeeded
        self.skipped = skipped
        self.failed = failed
    }
}

public struct MxrAccountMutationResult: Codable, Sendable, Equatable {
    public let account_id: String
    public let account_name: String
    public let succeeded: UInt32
    public let skipped: UInt32
    public let failed: UInt32
    public let error: String?

    public init(
        account_id: String,
        account_name: String,
        succeeded: UInt32,
        skipped: UInt32,
        failed: UInt32,
        error: String? = nil
    ) {
        self.account_id = account_id
        self.account_name = account_name
        self.succeeded = succeeded
        self.skipped = skipped
        self.failed = failed
        self.error = error
    }
}

public struct MxrMutationResult: Codable, Sendable, Equatable {
    public let requested: UInt32
    public let succeeded: UInt32
    public let skipped: UInt32
    public let failed: UInt32
    public let accounts: [MxrAccountMutationResult]
    public let mutation_id: String?
    public let undo_unavailable: Bool

    enum CodingKeys: String, CodingKey {
        case requested, succeeded, skipped, failed, accounts, mutation_id, undo_unavailable
    }

    public init(
        requested: UInt32,
        succeeded: UInt32,
        skipped: UInt32,
        failed: UInt32,
        accounts: [MxrAccountMutationResult] = [],
        mutation_id: String? = nil,
        undo_unavailable: Bool = false
    ) {
        self.requested = requested
        self.succeeded = succeeded
        self.skipped = skipped
        self.failed = failed
        self.accounts = accounts
        self.mutation_id = mutation_id
        self.undo_unavailable = undo_unavailable
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        requested = try container.decodeIfPresent(UInt32.self, forKey: .requested) ?? 0
        succeeded = try container.decodeIfPresent(UInt32.self, forKey: .succeeded) ?? 0
        skipped = try container.decodeIfPresent(UInt32.self, forKey: .skipped) ?? 0
        failed = try container.decodeIfPresent(UInt32.self, forKey: .failed) ?? 0
        accounts = try container.decodeIfPresent([MxrAccountMutationResult].self, forKey: .accounts) ?? []
        mutation_id = try container.decodeIfPresent(String.self, forKey: .mutation_id)
        undo_unavailable = try container.decodeIfPresent(Bool.self, forKey: .undo_unavailable) ?? false
    }
}

public struct MxrJobFailure: Codable, Sendable, Equatable {
    public let message_id: String
    public let error: String

    public init(message_id: String, error: String) {
        self.message_id = message_id
        self.error = error
    }
}

public enum MxrSelectionData: Codable, Sendable, Equatable {
    case search(query: String, accountID: String? = nil)

    private enum CodingKeys: String, CodingKey {
        case kind, query, account_id
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .kind)
        switch kind {
        case "search":
            let query = try container.decode(String.self, forKey: .query)
            let accountID = try container.decodeIfPresent(String.self, forKey: .account_id)
            self = .search(query: query, accountID: accountID)
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .kind,
                in: container,
                debugDescription: "Unknown selection kind: \(kind)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .search(let query, let accountID):
            try container.encode("search", forKey: .kind)
            try container.encode(query, forKey: .query)
            try container.encodeIfPresent(accountID, forKey: .account_id)
        }
    }
}

public struct MxrJob: Codable, Sendable, Equatable, Identifiable {
    public var id: String { job_id }
    public let job_id: String
    public let kind: String
    public let status: MxrJobStatus
    public let progress: MxrJobProgress
    public let undo_ids: [String]
    public let error: String?
    public let started_at: Int64
    public let finished_at: Int64?
    public let result: MxrMutationResult?
    public let selection: MxrSelectionData?
    public let failures: [MxrJobFailure]
    public let paused_until: Int64?
    public let action: MxrMutationCommand?
    public let undo_id_count: UInt32
    public let failure_count: UInt32

    enum CodingKeys: String, CodingKey {
        case job_id, kind, status, progress, undo_ids, error, started_at, finished_at
        case result, selection, failures, paused_until, action, undo_id_count, failure_count
    }

    public init(
        job_id: String,
        kind: String,
        status: MxrJobStatus,
        progress: MxrJobProgress,
        undo_ids: [String] = [],
        error: String? = nil,
        started_at: Int64 = 0,
        finished_at: Int64? = nil,
        result: MxrMutationResult? = nil,
        selection: MxrSelectionData? = nil,
        failures: [MxrJobFailure] = [],
        paused_until: Int64? = nil,
        action: MxrMutationCommand? = nil,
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
        self.result = result
        self.selection = selection
        self.failures = failures
        self.paused_until = paused_until
        self.action = action
        self.undo_id_count = undo_id_count
        self.failure_count = failure_count
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        job_id = try container.decode(String.self, forKey: .job_id)
        kind = try container.decode(String.self, forKey: .kind)
        status = try container.decode(MxrJobStatus.self, forKey: .status)
        progress = try container.decode(MxrJobProgress.self, forKey: .progress)
        undo_ids = try container.decodeIfPresent([String].self, forKey: .undo_ids) ?? []
        error = try container.decodeIfPresent(String.self, forKey: .error)
        started_at = try container.decodeIfPresent(Int64.self, forKey: .started_at) ?? 0
        finished_at = try container.decodeIfPresent(Int64.self, forKey: .finished_at)
        result = try container.decodeIfPresent(MxrMutationResult.self, forKey: .result)
        selection = try container.decodeIfPresent(MxrSelectionData.self, forKey: .selection)
        failures = try container.decodeIfPresent([MxrJobFailure].self, forKey: .failures) ?? []
        paused_until = try container.decodeIfPresent(Int64.self, forKey: .paused_until)
        action = try container.decodeIfPresent(MxrMutationCommand.self, forKey: .action)
        undo_id_count = try container.decodeIfPresent(UInt32.self, forKey: .undo_id_count) ?? 0
        failure_count = try container.decodeIfPresent(UInt32.self, forKey: .failure_count) ?? 0
    }
}
