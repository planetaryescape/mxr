import Darwin
import Foundation

public struct MxrArchiveIdentity: Codable, Sendable, Equatable, Hashable {
    public let operation_id: String
    public let caller_id: String
    public let workspace: MxrWorkspaceIdentity

    public init(
        operation_id: String,
        caller_id: String,
        workspace: MxrWorkspaceIdentity
    ) {
        self.operation_id = operation_id
        self.caller_id = caller_id
        self.workspace = workspace
    }
}

public enum MxrArchiveItemState: String, Codable, Sendable, Equatable, Hashable {
    case pending
    case unknown
    case providerSucceeded = "provider_succeeded"
    case completed
    case notExecuted = "not_executed"
}

public struct MxrArchiveItem: Codable, Sendable, Equatable {
    public let message_id: String
    public let account_id: String
    public let provider_id: String
    public let was_inbox: Bool
    public let prior_flags_bits: UInt32
    public let prior_label_provider_ids: [String]
    public let state: MxrArchiveItemState
    public let reason: String?

    enum CodingKeys: String, CodingKey {
        case message_id, account_id, provider_id, was_inbox, prior_flags_bits
        case prior_label_provider_ids, state, reason
    }

    public init(
        message_id: String,
        account_id: String,
        provider_id: String,
        was_inbox: Bool,
        prior_flags_bits: UInt32 = 0,
        prior_label_provider_ids: [String] = [],
        state: MxrArchiveItemState,
        reason: String? = nil
    ) {
        self.message_id = message_id
        self.account_id = account_id
        self.provider_id = provider_id
        self.was_inbox = was_inbox
        self.prior_flags_bits = prior_flags_bits
        self.prior_label_provider_ids = prior_label_provider_ids
        self.state = state
        self.reason = reason
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        message_id = try container.decode(String.self, forKey: .message_id)
        account_id = try container.decode(String.self, forKey: .account_id)
        provider_id = try container.decodeIfPresent(String.self, forKey: .provider_id) ?? ""
        was_inbox = try container.decodeIfPresent(Bool.self, forKey: .was_inbox) ?? false
        prior_flags_bits = try container.decodeIfPresent(UInt32.self, forKey: .prior_flags_bits) ?? 0
        prior_label_provider_ids = try container.decodeIfPresent([String].self, forKey: .prior_label_provider_ids) ?? []
        state = try container.decode(MxrArchiveItemState.self, forKey: .state)
        reason = try container.decodeIfPresent(String.self, forKey: .reason)
    }
}

public struct MxrArchiveOperation: Codable, Sendable, Equatable {
    public let identity: MxrArchiveIdentity
    public let review_id: String
    public let mutation_id: String
    public let accepted: Bool
    public let undo_available: Bool
    public let running: Bool
    public let started_at: Int64
    public let items: [MxrArchiveItem]

    enum CodingKeys: String, CodingKey {
        case identity, review_id, mutation_id, accepted, undo_available, running, started_at, items
    }

    public init(
        identity: MxrArchiveIdentity,
        review_id: String,
        mutation_id: String,
        accepted: Bool,
        undo_available: Bool = false,
        running: Bool = false,
        started_at: Int64 = 0,
        items: [MxrArchiveItem] = []
    ) {
        self.identity = identity
        self.review_id = review_id
        self.mutation_id = mutation_id
        self.accepted = accepted
        self.undo_available = undo_available
        self.running = running
        self.started_at = started_at
        self.items = items
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        identity = try container.decode(MxrArchiveIdentity.self, forKey: .identity)
        review_id = try container.decode(String.self, forKey: .review_id)
        mutation_id = try container.decode(String.self, forKey: .mutation_id)
        accepted = try container.decode(Bool.self, forKey: .accepted)
        undo_available = try container.decodeIfPresent(Bool.self, forKey: .undo_available) ?? false
        running = try container.decodeIfPresent(Bool.self, forKey: .running) ?? false
        started_at = try container.decodeIfPresent(Int64.self, forKey: .started_at) ?? 0
        items = try container.decodeIfPresent([MxrArchiveItem].self, forKey: .items) ?? []
    }

    public var isSettled: Bool {
        accepted && !running && items.allSatisfy { $0.state != .pending }
    }

    public var isCompleted: Bool {
        items.allSatisfy { $0.state == .completed }
    }
}

public enum MxrMutationCommand: Codable, Sendable, Equatable {
    case archive(messageIDs: [String])
    case readAndArchive(messageIDs: [String])
    case trash(messageIDs: [String])
    case spam(messageIDs: [String])
    case star(messageIDs: [String], starred: Bool)
    case setRead(messageIDs: [String], read: Bool)
    case modifyLabels(messageIDs: [String], add: [String], remove: [String])
    case move(messageIDs: [String], targetLabel: String)
    case route(
        messageIDs: [String],
        toLabel: String,
        fromQueueLabel: String,
        archive: Bool = false,
        dryRun: Bool = false
    )

    private enum CodingKeys: String, CodingKey {
        case mutation
        case message_ids
        case starred
        case read
        case add
        case remove
        case target_label
        case to_label
        case from_queue_label
        case archive
        case dry_run
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .mutation)
        let messageIDs = try container.decodeIfPresent([String].self, forKey: .message_ids) ?? []
        switch kind {
        case "Archive":
            self = .archive(messageIDs: messageIDs)
        case "ReadAndArchive":
            self = .readAndArchive(messageIDs: messageIDs)
        case "Trash":
            self = .trash(messageIDs: messageIDs)
        case "Spam":
            self = .spam(messageIDs: messageIDs)
        case "Star":
            let starred = try container.decode(Bool.self, forKey: .starred)
            self = .star(messageIDs: messageIDs, starred: starred)
        case "SetRead":
            let read = try container.decode(Bool.self, forKey: .read)
            self = .setRead(messageIDs: messageIDs, read: read)
        case "ModifyLabels":
            let add = try container.decodeIfPresent([String].self, forKey: .add) ?? []
            let remove = try container.decodeIfPresent([String].self, forKey: .remove) ?? []
            self = .modifyLabels(messageIDs: messageIDs, add: add, remove: remove)
        case "Move":
            let targetLabel = try container.decode(String.self, forKey: .target_label)
            self = .move(messageIDs: messageIDs, targetLabel: targetLabel)
        case "Route":
            let toLabel = try container.decode(String.self, forKey: .to_label)
            let fromQueueLabel = try container.decode(String.self, forKey: .from_queue_label)
            let archive = try container.decodeIfPresent(Bool.self, forKey: .archive) ?? false
            let dryRun = try container.decodeIfPresent(Bool.self, forKey: .dry_run) ?? false
            self = .route(
                messageIDs: messageIDs,
                toLabel: toLabel,
                fromQueueLabel: fromQueueLabel,
                archive: archive,
                dryRun: dryRun
            )
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .mutation,
                in: container,
                debugDescription: "Unknown mutation command: \(kind)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .archive(let messageIDs):
            try container.encode("Archive", forKey: .mutation)
            try container.encode(messageIDs, forKey: .message_ids)
        case .readAndArchive(let messageIDs):
            try container.encode("ReadAndArchive", forKey: .mutation)
            try container.encode(messageIDs, forKey: .message_ids)
        case .trash(let messageIDs):
            try container.encode("Trash", forKey: .mutation)
            try container.encode(messageIDs, forKey: .message_ids)
        case .spam(let messageIDs):
            try container.encode("Spam", forKey: .mutation)
            try container.encode(messageIDs, forKey: .message_ids)
        case .star(let messageIDs, let starred):
            try container.encode("Star", forKey: .mutation)
            try container.encode(messageIDs, forKey: .message_ids)
            try container.encode(starred, forKey: .starred)
        case .setRead(let messageIDs, let read):
            try container.encode("SetRead", forKey: .mutation)
            try container.encode(messageIDs, forKey: .message_ids)
            try container.encode(read, forKey: .read)
        case .modifyLabels(let messageIDs, let add, let remove):
            try container.encode("ModifyLabels", forKey: .mutation)
            try container.encode(messageIDs, forKey: .message_ids)
            try container.encode(add, forKey: .add)
            try container.encode(remove, forKey: .remove)
        case .move(let messageIDs, let targetLabel):
            try container.encode("Move", forKey: .mutation)
            try container.encode(messageIDs, forKey: .message_ids)
            try container.encode(targetLabel, forKey: .target_label)
        case .route(let messageIDs, let toLabel, let fromQueueLabel, let archive, let dryRun):
            try container.encode("Route", forKey: .mutation)
            try container.encode(messageIDs, forKey: .message_ids)
            try container.encode(toLabel, forKey: .to_label)
            try container.encode(fromQueueLabel, forKey: .from_queue_label)
            try container.encode(archive, forKey: .archive)
            try container.encode(dryRun, forKey: .dry_run)
        }
    }
}

public struct MxrArchiveJournal: Sendable {
    public let rootURL: URL

    public init(dataDirectory: URL) throws {
        let root = dataDirectory.appendingPathComponent("archive-operations", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        } catch {
            throw MxrError.transport(message: "Could not create archive journal directory: \(error.localizedDescription)")
        }
        self.rootURL = root
    }

    public static func openExisting(dataDirectory: URL) throws -> MxrArchiveJournal? {
        let root = dataDirectory.appendingPathComponent("archive-operations", isDirectory: true)
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: root.path, isDirectory: &isDir), isDir.boolValue else {
            return nil
        }
        return MxrArchiveJournal(validatedRoot: root)
    }

    private init(validatedRoot: URL) {
        self.rootURL = validatedRoot
    }

    public func callerID() throws -> String {
        let path = rootURL.appendingPathComponent("caller-id", isDirectory: false)
        if let existing = try readCallerID(at: path) {
            return existing
        }
        let generated = UUID().uuidString.lowercased()
        let temp = rootURL.appendingPathComponent(".caller-id-\(UUID().uuidString.lowercased()).tmp", isDirectory: false)
        defer {
            try? FileManager.default.removeItem(at: temp)
        }
        guard let data = generated.data(using: .utf8) else {
            throw MxrError.transport(message: "Could not encode caller ID.")
        }
        do {
            try data.write(to: temp, options: .withoutOverwriting)
        } catch {
            throw MxrError.transport(message: "Could not write archive journal caller ID: \(error.localizedDescription)")
        }
        do {
            try FileManager.default.linkItem(at: temp, to: path)
            return generated
        } catch {
            if let existing = try readCallerID(at: path) {
                return existing
            }
            throw MxrError.transport(message: "Could not persist archive journal caller ID: \(error.localizedDescription)")
        }
    }

    public func makeIdentity(
        workspace: MxrWorkspaceIdentity,
        operationID: String? = nil
    ) throws -> MxrArchiveIdentity {
        let resolvedOpID = operationID ?? UUID().uuidString.lowercased()
        guard UUID(uuidString: resolvedOpID) != nil else {
            throw MxrError.decoding(message: "Archive operation_id must be a valid UUID.")
        }
        return MxrArchiveIdentity(
            operation_id: resolvedOpID,
            caller_id: try callerID(),
            workspace: workspace
        )
    }

    public func retain(_ operation: MxrArchiveOperation) throws {
        let fileURL = try operationURL(for: operation.identity.operation_id)
        let lockURL = rootURL.appendingPathComponent(".\(operation.identity.operation_id).lock", isDirectory: false)
        let lockFD = Darwin.open(lockURL.path, O_CREAT | O_RDWR | O_EXLOCK, S_IRUSR | S_IWUSR)
        guard lockFD >= 0 else {
            throw MxrError.transport(message: "Could not acquire archive journal lock for \(operation.identity.operation_id).")
        }
        defer {
            Darwin.close(lockFD)
        }

        if FileManager.default.fileExists(atPath: fileURL.path) {
            let existing = try load(operationID: operation.identity.operation_id)
            if existing.identity != operation.identity || existing.review_id != operation.review_id {
                throw MxrError.workspaceConflict(
                    message: "Archive journal identity conflict for operation \(operation.identity.operation_id)."
                )
            }
        }
        let encoded: Data
        do {
            encoded = try MxrJSON.makeEncoder().encode(operation)
        } catch {
            throw MxrError.decoding(message: "Could not encode archive operation: \(error.localizedDescription)")
        }
        do {
            try encoded.write(to: fileURL, options: .atomic)
        } catch {
            throw MxrError.transport(message: "Could not retain archive operation in journal: \(error.localizedDescription)")
        }
    }

    public func load(operationID: String) throws -> MxrArchiveOperation {
        let fileURL = try operationURL(for: operationID)
        let data: Data
        do {
            data = try Data(contentsOf: fileURL)
        } catch {
            throw MxrError.transport(message: "Could not load archive operation \(operationID): \(error.localizedDescription)")
        }
        do {
            return try MxrJSON.makeDecoder().decode(MxrArchiveOperation.self, from: data)
        } catch {
            throw MxrError.decoding(message: "Invalid archive journal entry for \(operationID): \(error.localizedDescription)")
        }
    }

    public func list() throws -> [MxrArchiveOperation] {
        let entries: [URL]
        do {
            entries = try FileManager.default.contentsOfDirectory(
                at: rootURL,
                includingPropertiesForKeys: nil,
                options: [.skipsHiddenFiles]
            )
        } catch {
            throw MxrError.transport(message: "Could not list archive journal: \(error.localizedDescription)")
        }
        let decoder = MxrJSON.makeDecoder()
        var operations: [MxrArchiveOperation] = []
        for entry in entries where entry.pathExtension == "json" {
            let data: Data
            do {
                data = try Data(contentsOf: entry)
            } catch {
                throw MxrError.transport(message: "Could not read archive journal file \(entry.lastPathComponent): \(error.localizedDescription)")
            }
            do {
                operations.append(try decoder.decode(MxrArchiveOperation.self, from: data))
            } catch {
                throw MxrError.decoding(message: "Invalid archive journal entry \(entry.lastPathComponent): \(error.localizedDescription)")
            }
        }
        return operations.sorted { $0.started_at < $1.started_at }
    }

    private func operationURL(for operationID: String) throws -> URL {
        guard UUID(uuidString: operationID) != nil else {
            throw MxrError.decoding(message: "Archive operation_id must be a valid UUID.")
        }
        return rootURL.appendingPathComponent("\(operationID).json", isDirectory: false)
    }

    private func readCallerID(at url: URL) throws -> String? {
        guard FileManager.default.fileExists(atPath: url.path) else {
            return nil
        }
        let raw: String
        do {
            raw = try String(contentsOf: url, encoding: .utf8)
                .trimmingCharacters(in: .whitespacesAndNewlines)
        } catch {
            throw MxrError.transport(message: "Could not read archive journal caller ID: \(error.localizedDescription)")
        }
        guard UUID(uuidString: raw) != nil else {
            throw MxrError.decoding(message: "Invalid caller ID in archive journal.")
        }
        return raw
    }
}
