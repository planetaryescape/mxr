import Foundation
import MxrCore

public struct MxrIPCMessage: Codable, Sendable, Equatable {
    public let expected_workspace: MxrWorkspaceIdentity?
    public let id: UInt64
    public let source: MxrClientKind
    public let payload: MxrIPCPayload

    public init(
        id: UInt64,
        source: MxrClientKind,
        payload: MxrIPCPayload,
        expectedWorkspace: MxrWorkspaceIdentity? = nil
    ) {
        self.expected_workspace = expectedWorkspace
        self.id = id
        self.source = source
        self.payload = payload
    }

    enum CodingKeys: String, CodingKey {
        case expected_workspace, id, source, payload
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        expected_workspace = try container.decodeIfPresent(MxrWorkspaceIdentity.self, forKey: .expected_workspace)
        id = try container.decode(UInt64.self, forKey: .id)
        source = try container.decodeIfPresent(MxrClientKind.self, forKey: .source) ?? .cli
        payload = try container.decode(MxrIPCPayload.self, forKey: .payload)
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let expected_workspace {
            try container.encode(expected_workspace, forKey: .expected_workspace)
        }
        try container.encode(id, forKey: .id)
        try container.encode(source, forKey: .source)
        try container.encode(payload, forKey: .payload)
    }
}

public enum MxrIPCPayload: Codable, Sendable, Equatable {
    case request(MxrIPCRequest)
    case response(MxrIPCResponse)
    case event(MxrLiveEvent)

    private enum TypeKey: String, CodingKey {
        case type
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: TypeKey.self)
        let typeName = try container.decode(String.self, forKey: .type)
        switch typeName {
        case "Request":
            self = .request(try MxrIPCRequest(from: decoder))
        case "Response":
            self = .response(try MxrIPCResponse(from: decoder))
        case "Event":
            self = .event(try MxrLiveEvent(from: decoder))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown IPC payload type: \(typeName)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        switch self {
        case .request(let request):
            try request.encodeTaggedPayload(to: encoder)
        case .response(let response):
            try response.encodeTaggedPayload(to: encoder)
        case .event(let event):
            var fields = event.mergedWireFields()
            fields["type"] = .string("Event")
            var single = encoder.singleValueContainer()
            try single.encode(fields)
        }
    }
}

public enum MxrIPCRequest: Sendable, Equatable {
    case declareClient(kind: MxrClientKind, protocolVersion: Int)
    case restrictToLocalReads
    case authenticate(token: String)
    case ping
    case getStatus
    case getDaemonIdentity
    case getArchiveWorkspace
    case listAccounts
    case listEnvelopes(
        labelID: String? = nil,
        accountID: String? = nil,
        limit: UInt32 = 50,
        offset: UInt32 = 0,
        labelRole: String? = nil
    )
    case listThreads(
        accountID: String? = nil,
        labelID: String? = nil,
        limit: UInt32 = 50,
        offset: UInt32 = 0,
        sort: String? = nil,
        labelRole: String? = nil
    )
    case getEnvelope(messageID: String)
    case getBody(messageID: String)
    case getThread(threadID: String, limit: UInt32? = nil)
    case listLabels(accountID: String? = nil, allAccounts: Bool = false)
    case createLabel(name: String, color: String? = nil, accountID: String? = nil)
    case systemMailboxCounts(accountID: String? = nil)
    case count(query: String, accountID: String? = nil, mode: String? = nil)
    case search(
        query: String,
        limit: UInt32 = 50,
        offset: UInt32 = 0,
        accountID: String? = nil,
        mode: String? = nil,
        sort: String? = nil,
        explain: Bool = false,
        limitFromConfig: Bool = false
    )
    case previewArchive(identity: MxrArchiveIdentity, mutation: MxrMutationCommand)
    case submitArchive(identity: MxrArchiveIdentity, reviewID: String, mutation: MxrMutationCommand)
    case getArchiveOperation(identity: MxrArchiveIdentity)
    case listJobs
    case getJob(jobID: String)
    case getAttachmentTransferMetadata(messageID: String, attachmentID: String)
    case readAttachmentChunk(messageID: String, attachmentID: String, offset: UInt64, length: UInt32)
    case getEventChanges(since: String? = nil, limit: UInt32? = nil)
    case listCalendarEvents(accountID: String? = nil, limit: UInt32 = 50, sinceUTC: Int64? = nil)
    case exportCalendarIcs(messageID: String)
    case getCalDavStatus
    case listCalDavEvents(startUTC: Int64? = nil, endUTC: Int64? = nil, limit: UInt32 = 200)
    case setCalDavConnection(connection: MxrCalDavConnection?)
    case pushCalendarEventCalDav(messageID: String, dryRun: Bool = false, force: Bool = false)
    case deleteCalendarEventCalDav(messageID: String, dryRun: Bool = false, force: Bool = false)
    case raw(cmd: String, fields: [String: MxrJSONValue], isSafeRead: Bool = false)

    public var isSafeRead: Bool {
        switch self {
        case .ping,
            .getStatus,
            .getDaemonIdentity,
            .getArchiveWorkspace,
            .listAccounts,
            .listEnvelopes,
            .listThreads,
            .getEnvelope,
            .getBody,
            .getThread,
            .listLabels,
            .systemMailboxCounts,
            .count,
            .search,
            .previewArchive,
            .getArchiveOperation,
            .listJobs,
            .getJob,
            .getAttachmentTransferMetadata,
            .readAttachmentChunk,
            .getEventChanges,
            .listCalendarEvents,
            .exportCalendarIcs,
            .getCalDavStatus,
            .listCalDavEvents:
            return true
        case .pushCalendarEventCalDav(_, let dryRun, _),
            .deleteCalendarEventCalDav(_, let dryRun, _):
            return dryRun
        case .raw(_, _, let isSafeRead):
            return isSafeRead
        case .declareClient, .restrictToLocalReads, .authenticate, .createLabel, .submitArchive, .setCalDavConnection:
            return false
        }
    }

    public var commandName: String {
        switch self {
        case .declareClient: return "DeclareClient"
        case .restrictToLocalReads: return "RestrictToLocalReads"
        case .authenticate: return "Authenticate"
        case .ping: return "Ping"
        case .getStatus: return "GetStatus"
        case .getDaemonIdentity: return "GetDaemonIdentity"
        case .getArchiveWorkspace: return "GetArchiveWorkspace"
        case .listAccounts: return "ListAccounts"
        case .listEnvelopes: return "ListEnvelopes"
        case .listThreads: return "ListThreads"
        case .getEnvelope: return "GetEnvelope"
        case .getBody: return "GetBody"
        case .getThread: return "GetThread"
        case .listLabels: return "ListLabels"
        case .createLabel: return "CreateLabel"
        case .systemMailboxCounts: return "SystemMailboxCounts"
        case .count: return "Count"
        case .search: return "Search"
        case .previewArchive: return "PreviewArchive"
        case .submitArchive: return "SubmitArchive"
        case .getArchiveOperation: return "GetArchiveOperation"
        case .listJobs: return "ListJobs"
        case .getJob: return "GetJob"
        case .getAttachmentTransferMetadata: return "GetAttachmentTransferMetadata"
        case .readAttachmentChunk: return "ReadAttachmentChunk"
        case .getEventChanges: return "GetEventChanges"
        case .listCalendarEvents: return "ListCalendarEvents"
        case .exportCalendarIcs: return "ExportCalendarIcs"
        case .getCalDavStatus: return "GetCalDavStatus"
        case .listCalDavEvents: return "ListCalDavEvents"
        case .setCalDavConnection: return "SetCalDavConnection"
        case .pushCalendarEventCalDav: return "PushCalendarEventCalDav"
        case .deleteCalendarEventCalDav: return "DeleteCalendarEventCalDav"
        case .raw(let cmd, _, _): return cmd
        }
    }

    var requiresWorkspaceVerification: Bool {
        switch self {
        case .declareClient, .restrictToLocalReads, .authenticate, .ping, .getStatus, .getDaemonIdentity, .getArchiveWorkspace:
            return false
        default:
            return true
        }
    }

    fileprivate func wireObject() throws -> [String: MxrJSONValue] {
        var object: [String: MxrJSONValue] = [
            "type": .string("Request"),
            "cmd": .string(commandName)
        ]
        switch self {
        case .declareClient(let kind, let protocolVersion):
            object["kind"] = .string(kind.rawValue)
            object["protocol_version"] = .integer(Int64(protocolVersion))
        case .restrictToLocalReads, .ping, .getStatus, .getDaemonIdentity, .getArchiveWorkspace, .listAccounts, .listJobs:
            break
        case .authenticate(let token):
            object["token"] = .string(token)
        case .listEnvelopes(let labelID, let accountID, let limit, let offset, let labelRole):
            object["label_id"] = labelID.map { .string($0) } ?? .null
            object["account_id"] = accountID.map { .string($0) } ?? .null
            object["limit"] = .integer(Int64(limit))
            object["offset"] = .integer(Int64(offset))
            if let labelRole {
                object["label_role"] = .string(labelRole)
            }
        case .listThreads(let accountID, let labelID, let limit, let offset, let sort, let labelRole):
            object["account_id"] = accountID.map { .string($0) } ?? .null
            object["label_id"] = labelID.map { .string($0) } ?? .null
            object["limit"] = .integer(Int64(limit))
            object["offset"] = .integer(Int64(offset))
            if let sort {
                object["sort"] = .string(sort)
            }
            if let labelRole {
                object["label_role"] = .string(labelRole)
            }
        case .getEnvelope(let messageID):
            object["message_id"] = .string(messageID)
        case .getBody(let messageID):
            object["message_id"] = .string(messageID)
        case .getThread(let threadID, let limit):
            object["thread_id"] = .string(threadID)
            if let limit {
                object["window"] = .object(["limit": .integer(Int64(limit))])
            }
        case .listLabels(let accountID, let allAccounts):
            object["account_id"] = accountID.map { .string($0) } ?? .null
            if allAccounts {
                object["all_accounts"] = .bool(true)
            }
        case .createLabel(let name, let color, let accountID):
            object["name"] = .string(name)
            object["color"] = color.map { .string($0) } ?? .null
            object["account_id"] = accountID.map { .string($0) } ?? .null
        case .systemMailboxCounts(let accountID):
            object["account_id"] = accountID.map { .string($0) } ?? .null
        case .count(let query, let accountID, let mode):
            object["query"] = .string(query)
            object["account_id"] = accountID.map { .string($0) } ?? .null
            object["mode"] = mode.map { .string($0) } ?? .null
        case .search(let query, let limit, let offset, let accountID, let mode, let sort, let explain, let limitFromConfig):
            object["query"] = .string(query)
            object["limit"] = .integer(Int64(limit))
            object["offset"] = .integer(Int64(offset))
            object["account_id"] = accountID.map { .string($0) } ?? .null
            object["mode"] = mode.map { .string($0) } ?? .null
            if let sort {
                object["sort"] = .string(sort)
            }
            object["explain"] = .bool(explain)
            if limitFromConfig {
                object["limit_from_config"] = .bool(true)
            }
        case .previewArchive(let identity, let mutation):
            object["identity"] = try Self.toJSONValue(identity)
            object["mutation"] = try Self.toJSONValue(mutation)
        case .submitArchive(let identity, let reviewID, let mutation):
            object["identity"] = try Self.toJSONValue(identity)
            object["review_id"] = .string(reviewID)
            object["mutation"] = try Self.toJSONValue(mutation)
        case .getArchiveOperation(let identity):
            object["identity"] = try Self.toJSONValue(identity)
        case .getJob(let jobID):
            object["job_id"] = .string(jobID)
        case .getAttachmentTransferMetadata(let messageID, let attachmentID):
            object["message_id"] = .string(messageID)
            object["attachment_id"] = .string(attachmentID)
        case .readAttachmentChunk(let messageID, let attachmentID, let offset, let length):
            guard let safeOffset = Int64(exactly: offset) else {
                throw MxrError.framing(message: "Attachment chunk offset \(offset) exceeds supported range.")
            }
            object["message_id"] = .string(messageID)
            object["attachment_id"] = .string(attachmentID)
            object["offset"] = .integer(safeOffset)
            object["length"] = .integer(Int64(length))
        case .getEventChanges(let since, let limit):
            if let since {
                object["since"] = .string(since)
            }
            if let limit {
                object["limit"] = .integer(Int64(limit))
            }
        case .listCalendarEvents(let accountID, let limit, let sinceUTC):
            object["account_id"] = accountID.map { .string($0) } ?? .null
            object["limit"] = .integer(Int64(limit))
            if let sinceUTC {
                object["since_utc"] = .integer(sinceUTC)
            }
        case .exportCalendarIcs(let messageID):
            object["message_id"] = .string(messageID)
        case .getCalDavStatus:
            break
        case .listCalDavEvents(let startUTC, let endUTC, let limit):
            if let startUTC {
                object["start_utc"] = .integer(startUTC)
            }
            if let endUTC {
                object["end_utc"] = .integer(endUTC)
            }
            object["limit"] = .integer(Int64(limit))
        case .setCalDavConnection(let connection):
            if let connection {
                object["connection"] = try Self.toJSONValue(connection)
            } else {
                object["connection"] = .null
            }
        case .pushCalendarEventCalDav(let messageID, let dryRun, let force):
            object["message_id"] = .string(messageID)
            object["dry_run"] = .bool(dryRun)
            object["force"] = .bool(force)
        case .deleteCalendarEventCalDav(let messageID, let dryRun, let force):
            object["message_id"] = .string(messageID)
            object["dry_run"] = .bool(dryRun)
            object["force"] = .bool(force)
        case .raw(_, let fields, _):
            for (key, value) in fields where key != "type" && key != "cmd" {
                object[key] = value
            }
        }
        return object
    }

    private static func toJSONValue<T: Encodable>(_ value: T) throws -> MxrJSONValue {
        let data = try MxrJSON.makeEncoder().encode(value)
        return try MxrJSON.makeDecoder().decode(MxrJSONValue.self, from: data)
    }

    fileprivate func encodeTaggedPayload(to encoder: Encoder) throws {
        var single = encoder.singleValueContainer()
        try single.encode(try wireObject())
    }
}

extension MxrIPCRequest: Codable {
    public init(from decoder: Decoder) throws {
        let raw = try MxrJSONValue(from: decoder)
        guard let object = raw.objectValue,
              let cmd = object["cmd"]?.stringValue else {
            throw DecodingError.dataCorrupted(
                DecodingError.Context(codingPath: decoder.codingPath, debugDescription: "Missing IPC request cmd.")
            )
        }
        switch cmd {
        case "DeclareClient":
            guard let kindRaw = object["kind"]?.stringValue,
                  let kind = MxrClientKind(rawValue: kindRaw),
                  let version = object["protocol_version"]?.intValue else {
                throw DecodingError.dataCorrupted(
                    DecodingError.Context(codingPath: decoder.codingPath, debugDescription: "Invalid DeclareClient request.")
                )
            }
            self = .declareClient(kind: kind, protocolVersion: Int(version))
        case "RestrictToLocalReads":
            self = .restrictToLocalReads
        case "Authenticate":
            guard let token = object["token"]?.stringValue else {
                throw DecodingError.dataCorrupted(
                    DecodingError.Context(codingPath: decoder.codingPath, debugDescription: "Missing Authenticate token.")
                )
            }
            self = .authenticate(token: token)
        case "Ping":
            self = .ping
        case "GetStatus":
            self = .getStatus
        case "GetDaemonIdentity":
            self = .getDaemonIdentity
        case "GetArchiveWorkspace":
            self = .getArchiveWorkspace
        case "ListAccounts":
            self = .listAccounts
        case "ListJobs":
            self = .listJobs
        case "GetJob":
            guard let jobID = object["job_id"]?.stringValue else {
                throw DecodingError.dataCorrupted(
                    DecodingError.Context(codingPath: decoder.codingPath, debugDescription: "Missing GetJob job_id.")
                )
            }
            self = .getJob(jobID: jobID)
        default:
            var fields = object
            fields.removeValue(forKey: "type")
            fields.removeValue(forKey: "cmd")
            self = .raw(cmd: cmd, fields: fields)
        }
    }

    public func encode(to encoder: Encoder) throws {
        var object = try wireObject()
        object.removeValue(forKey: "type")
        var single = encoder.singleValueContainer()
        try single.encode(object)
    }
}

public enum MxrIPCResponse: Codable, Sendable, Equatable {
    case ok(MxrIPCResponseData)
    case error(
        message: String,
        kind: MxrIPCErrorKind,
        code: String?,
        retryable: Bool,
        details: MxrJSONValue?
    )

    private enum CodingKeys: String, CodingKey {
        case type, status, data, message, kind, code, retryable, details
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let status = try container.decode(String.self, forKey: .status)
        switch status {
        case "Ok":
            let data = try container.decode(MxrIPCResponseData.self, forKey: .data)
            self = .ok(data)
        case "Error":
            let message = try container.decode(String.self, forKey: .message)
            let kind = try container.decodeIfPresent(MxrIPCErrorKind.self, forKey: .kind) ?? .internal
            let rawCode = try container.decodeIfPresent(String.self, forKey: .code)
            let code = rawCode.flatMap { $0.isEmpty ? nil : $0 }
            let retryable = try container.decodeIfPresent(Bool.self, forKey: .retryable) ?? false
            let details = try container.decodeIfPresent(MxrJSONValue.self, forKey: .details)
            self = .error(message: message, kind: kind, code: code, retryable: retryable, details: details)
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .status,
                in: container,
                debugDescription: "Unknown IPC response status: \(status)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        try encodeBody(to: encoder, includeTypeTag: false)
    }

    fileprivate func encodeTaggedPayload(to encoder: Encoder) throws {
        try encodeBody(to: encoder, includeTypeTag: true)
    }

    private func encodeBody(to encoder: Encoder, includeTypeTag: Bool) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if includeTypeTag {
            try container.encode("Response", forKey: .type)
        }
        switch self {
        case .ok(let data):
            try container.encode("Ok", forKey: .status)
            try container.encode(data, forKey: .data)
        case .error(let message, let kind, let code, let retryable, let details):
            try container.encode("Error", forKey: .status)
            try container.encode(message, forKey: .message)
            try container.encode(kind, forKey: .kind)
            if let code, !code.isEmpty {
                try container.encode(code, forKey: .code)
            }
            try container.encode(retryable, forKey: .retryable)
            if let details {
                try container.encode(details, forKey: .details)
            }
        }
    }
}

public struct MxrIPCDaemonIdentity: Codable, Sendable, Equatable {
    public let protocol_version: Int
    public let daemon_version: String
    public let daemon_build_id: String
    public let daemon_pid: UInt32

    public init(
        protocol_version: Int,
        daemon_version: String,
        daemon_build_id: String,
        daemon_pid: UInt32
    ) {
        self.protocol_version = protocol_version
        self.daemon_version = daemon_version
        self.daemon_build_id = daemon_build_id
        self.daemon_pid = daemon_pid
    }
}

public struct MxrIPCStatus: Codable, Sendable, Equatable {
    public let uptime_secs: UInt64
    public let accounts: [String]
    public let total_messages: UInt32
    public let daemon_pid: UInt32?
    public let protocol_version: Int
    public let daemon_version: String?
    public let daemon_build_id: String?
    public let workspace_owner_supported: Bool
    public let repair_required: Bool
    public let degraded: Bool

    enum CodingKeys: String, CodingKey {
        case uptime_secs, accounts, total_messages, daemon_pid, protocol_version
        case daemon_version, daemon_build_id, workspace_owner_supported, repair_required, degraded
    }

    public init(
        uptime_secs: UInt64,
        accounts: [String],
        total_messages: UInt32,
        daemon_pid: UInt32? = nil,
        protocol_version: Int = MxrProtocol.currentVersion,
        daemon_version: String? = nil,
        daemon_build_id: String? = nil,
        workspace_owner_supported: Bool = true,
        repair_required: Bool = false,
        degraded: Bool = false
    ) {
        self.uptime_secs = uptime_secs
        self.accounts = accounts
        self.total_messages = total_messages
        self.daemon_pid = daemon_pid
        self.protocol_version = protocol_version
        self.daemon_version = daemon_version
        self.daemon_build_id = daemon_build_id
        self.workspace_owner_supported = workspace_owner_supported
        self.repair_required = repair_required
        self.degraded = degraded
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        uptime_secs = try container.decodeIfPresent(UInt64.self, forKey: .uptime_secs) ?? 0
        accounts = try container.decodeIfPresent([String].self, forKey: .accounts) ?? []
        total_messages = try container.decodeIfPresent(UInt32.self, forKey: .total_messages) ?? 0
        daemon_pid = try container.decodeIfPresent(UInt32.self, forKey: .daemon_pid)
        protocol_version = try container.decodeIfPresent(Int.self, forKey: .protocol_version) ?? 0
        daemon_version = try container.decodeIfPresent(String.self, forKey: .daemon_version)
        daemon_build_id = try container.decodeIfPresent(String.self, forKey: .daemon_build_id)
        workspace_owner_supported = try container.decodeIfPresent(Bool.self, forKey: .workspace_owner_supported) ?? false
        repair_required = try container.decodeIfPresent(Bool.self, forKey: .repair_required) ?? false
        degraded = try container.decodeIfPresent(Bool.self, forKey: .degraded) ?? false
    }
}

public struct MxrIPCAccountSummary: Codable, Sendable, Equatable, Identifiable {
    public var id: String { account_id }
    public let account_id: String
    public let key: String?
    public let name: String
    public let email: String
    public let provider_kind: String
    public let enabled: Bool
    public let is_default: Bool
    public let identity: MxrAccountIdentity?

    enum CodingKeys: String, CodingKey {
        case account_id, key, name, email, provider_kind, enabled, is_default, identity
    }

    public init(
        account_id: String,
        key: String? = nil,
        name: String,
        email: String,
        provider_kind: String,
        enabled: Bool = true,
        is_default: Bool = false,
        identity: MxrAccountIdentity? = nil
    ) {
        self.account_id = account_id
        self.key = key
        self.name = name
        self.email = email
        self.provider_kind = provider_kind
        self.enabled = enabled
        self.is_default = is_default
        self.identity = identity
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try container.decode(String.self, forKey: .account_id)
        key = try container.decodeIfPresent(String.self, forKey: .key)
        name = try container.decodeIfPresent(String.self, forKey: .name) ?? ""
        email = try container.decodeIfPresent(String.self, forKey: .email) ?? ""
        provider_kind = try container.decodeIfPresent(String.self, forKey: .provider_kind) ?? ""
        enabled = try container.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
        is_default = try container.decodeIfPresent(Bool.self, forKey: .is_default) ?? false
        identity = try container.decodeIfPresent(MxrAccountIdentity.self, forKey: .identity)
    }
}

public struct MxrIPCEnvelope: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let account_id: String
    public let provider_id: String
    public let thread_id: String
    public let from: MxrAddress
    public let to: [MxrAddress]
    public let cc: [MxrAddress]
    public let subject: String
    public let date: Date
    public let flags: String
    public let snippet: String
    public let has_attachments: Bool
    public let size_bytes: UInt64

    enum CodingKeys: String, CodingKey {
        case id, account_id, provider_id, thread_id, from, to, cc, subject, date, flags, snippet, has_attachments, size_bytes
    }

    public init(
        id: String,
        account_id: String,
        provider_id: String,
        thread_id: String,
        from: MxrAddress,
        to: [MxrAddress] = [],
        cc: [MxrAddress] = [],
        subject: String,
        date: Date,
        flags: String = "",
        snippet: String = "",
        has_attachments: Bool = false,
        size_bytes: UInt64 = 0
    ) {
        self.id = id
        self.account_id = account_id
        self.provider_id = provider_id
        self.thread_id = thread_id
        self.from = from
        self.to = to
        self.cc = cc
        self.subject = subject
        self.date = date
        self.flags = flags
        self.snippet = snippet
        self.has_attachments = has_attachments
        self.size_bytes = size_bytes
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        account_id = try container.decode(String.self, forKey: .account_id)
        provider_id = try container.decodeIfPresent(String.self, forKey: .provider_id) ?? ""
        thread_id = try container.decode(String.self, forKey: .thread_id)
        from = try container.decode(MxrAddress.self, forKey: .from)
        to = try container.decodeIfPresent([MxrAddress].self, forKey: .to) ?? []
        cc = try container.decodeIfPresent([MxrAddress].self, forKey: .cc) ?? []
        subject = try container.decodeIfPresent(String.self, forKey: .subject) ?? ""
        date = try container.decode(Date.self, forKey: .date)
        flags = try container.decodeIfPresent(String.self, forKey: .flags) ?? ""
        snippet = try container.decodeIfPresent(String.self, forKey: .snippet) ?? ""
        has_attachments = try container.decodeIfPresent(Bool.self, forKey: .has_attachments) ?? false
        size_bytes = try container.decodeIfPresent(UInt64.self, forKey: .size_bytes) ?? 0
    }
}

public struct MxrIPCThread: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let account_id: String
    public let subject: String
    public let participants: [MxrAddress]
    public let message_count: UInt32
    public let unread_count: UInt32
    public let latest_date: Date
    public let snippet: String
    public let message_ids: [String]

    enum CodingKeys: String, CodingKey {
        case id, account_id, subject, participants, message_count, unread_count, latest_date, snippet, message_ids
    }

    public init(
        id: String,
        account_id: String,
        subject: String,
        participants: [MxrAddress] = [],
        message_count: UInt32 = 0,
        unread_count: UInt32 = 0,
        latest_date: Date,
        snippet: String = "",
        message_ids: [String] = []
    ) {
        self.id = id
        self.account_id = account_id
        self.subject = subject
        self.participants = participants
        self.message_count = message_count
        self.unread_count = unread_count
        self.latest_date = latest_date
        self.snippet = snippet
        self.message_ids = message_ids
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        account_id = try container.decode(String.self, forKey: .account_id)
        subject = try container.decodeIfPresent(String.self, forKey: .subject) ?? ""
        participants = try container.decodeIfPresent([MxrAddress].self, forKey: .participants) ?? []
        message_count = try container.decodeIfPresent(UInt32.self, forKey: .message_count) ?? 0
        unread_count = try container.decodeIfPresent(UInt32.self, forKey: .unread_count) ?? 0
        latest_date = try container.decode(Date.self, forKey: .latest_date)
        snippet = try container.decodeIfPresent(String.self, forKey: .snippet) ?? ""
        message_ids = try container.decodeIfPresent([String].self, forKey: .message_ids) ?? []
    }
}

public struct MxrIPCThreadDetail: Codable, Sendable, Equatable {
    public let thread: MxrIPCThread
    public let messages: [MxrIPCEnvelope]

    public init(thread: MxrIPCThread, messages: [MxrIPCEnvelope]) {
        self.thread = thread
        self.messages = messages
    }
}

public struct MxrIPCAttachmentMeta: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let message_id: String
    public let filename: String
    public let mime_type: String
    public let content_id: String?
    public let content_location: String?
    public let size_bytes: UInt64
    public let provider_id: String

    enum CodingKeys: String, CodingKey {
        case id, message_id, filename, mime_type, content_id, content_location, size_bytes, provider_id
    }

    public init(
        id: String,
        message_id: String,
        filename: String,
        mime_type: String,
        content_id: String? = nil,
        content_location: String? = nil,
        size_bytes: UInt64 = 0,
        provider_id: String = ""
    ) {
        self.id = id
        self.message_id = message_id
        self.filename = filename
        self.mime_type = mime_type
        self.content_id = content_id
        self.content_location = content_location
        self.size_bytes = size_bytes
        self.provider_id = provider_id
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        message_id = try container.decodeIfPresent(String.self, forKey: .message_id) ?? ""
        filename = try container.decodeIfPresent(String.self, forKey: .filename) ?? ""
        mime_type = try container.decodeIfPresent(String.self, forKey: .mime_type) ?? "application/octet-stream"
        content_id = try container.decodeIfPresent(String.self, forKey: .content_id)
        content_location = try container.decodeIfPresent(String.self, forKey: .content_location)
        size_bytes = try container.decodeIfPresent(UInt64.self, forKey: .size_bytes) ?? 0
        provider_id = try container.decodeIfPresent(String.self, forKey: .provider_id) ?? ""
    }
}

public struct MxrIPCMessageBody: Codable, Sendable, Equatable {
    public let message_id: String
    public let text_plain: String?
    public let text_html: String?
    public let attachments: [MxrIPCAttachmentMeta]

    enum CodingKeys: String, CodingKey {
        case message_id, text_plain, text_html, attachments
    }

    public init(
        message_id: String,
        text_plain: String? = nil,
        text_html: String? = nil,
        attachments: [MxrIPCAttachmentMeta] = []
    ) {
        self.message_id = message_id
        self.text_plain = text_plain
        self.text_html = text_html
        self.attachments = attachments
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        message_id = try container.decode(String.self, forKey: .message_id)
        text_plain = try container.decodeIfPresent(String.self, forKey: .text_plain)
        text_html = try container.decodeIfPresent(String.self, forKey: .text_html)
        attachments = try container.decodeIfPresent([MxrIPCAttachmentMeta].self, forKey: .attachments) ?? []
    }
}

public struct MxrIPCLabel: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let account_id: String
    public let name: String
    public let kind: String
    public let provider_id: String
    public let role: String?
    public let color: String?
    public let unread_count: UInt32
    public let total_count: UInt32
}

public struct MxrIPCSystemMailboxCount: Codable, Sendable, Equatable {
    public let role: String
    public let unread: UInt32
    public let total: UInt32

    public init(role: String, unread: UInt32, total: UInt32) {
        self.role = role
        self.unread = unread
        self.total = total
    }
}

public struct MxrIPCSearchResultItem: Codable, Sendable, Equatable {
    public let message_id: String
    public let account_id: String
    public let thread_id: String
    public let score: Double
    public let mode: String
}

public struct MxrIPCSearchResults: Codable, Sendable, Equatable {
    public let results: [MxrIPCSearchResultItem]
    public let total: UInt32?
    public let has_more: Bool
    public let next_offset: UInt32?
    public let limit: UInt32?

    enum CodingKeys: String, CodingKey {
        case results, total, has_more, next_offset, limit
    }

    public init(
        results: [MxrIPCSearchResultItem],
        total: UInt32? = nil,
        has_more: Bool = false,
        next_offset: UInt32? = nil,
        limit: UInt32? = nil
    ) {
        self.results = results
        self.total = total
        self.has_more = has_more
        self.next_offset = next_offset
        self.limit = limit
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        results = try container.decodeIfPresent([MxrIPCSearchResultItem].self, forKey: .results) ?? []
        total = try container.decodeIfPresent(UInt32.self, forKey: .total)
        has_more = try container.decodeIfPresent(Bool.self, forKey: .has_more) ?? false
        next_offset = try container.decodeIfPresent(UInt32.self, forKey: .next_offset)
        limit = try container.decodeIfPresent(UInt32.self, forKey: .limit)
    }
}

public enum MxrIPCResponseData: Codable, Sendable, Equatable {
    case ack
    case authenticated
    case pong
    case daemonIdentity(MxrIPCDaemonIdentity)
    case status(MxrIPCStatus)
    case archiveWorkspace(MxrWorkspaceIdentity)
    case accounts([MxrIPCAccountSummary])
    case envelopes([MxrIPCEnvelope])
    case threads([MxrIPCThread])
    case thread(MxrIPCThreadDetail)
    case body(MxrIPCMessageBody)
    case labels([MxrIPCLabel])
    case label(MxrIPCLabel)
    case systemMailboxCounts([MxrIPCSystemMailboxCount])
    case count(UInt32)
    case searchResults(MxrIPCSearchResults)
    case archiveOperation(MxrArchiveOperation)
    case jobs([MxrJob])
    case job(MxrJob)
    case attachmentTransferMetadata(MxrAttachmentTransferMeta)
    case attachmentChunk(MxrAttachmentChunk)
    case eventChanges(MxrLiveChangesResponse)
    case calendarEvents([MxrCalendarEvent])
    case calendarIcs(MxrCalendarIcsResponse)
    case calDavStatus(MxrCalDavStatus)
    case calDavEvents(MxrCalDavEventsResponse)
    case calDavWrite(MxrCalDavWriteResult)
    case raw(kind: String, fields: [String: MxrJSONValue])

    private enum KindKey: String, CodingKey {
        case kind, workspace, accounts, envelopes, threads, body, labels, label, mailboxes
        case count, operation, jobs, job, metadata, chunk, events, ics, filename, status, result
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: KindKey.self)
        let kind = try container.decode(String.self, forKey: .kind)
        switch kind {
        case "Ack":
            self = .ack
        case "Authenticated":
            self = .authenticated
        case "Pong":
            self = .pong
        case "DaemonIdentity":
            self = .daemonIdentity(try MxrIPCDaemonIdentity(from: decoder))
        case "Status":
            self = .status(try MxrIPCStatus(from: decoder))
        case "ArchiveWorkspace":
            self = .archiveWorkspace(try container.decode(MxrWorkspaceIdentity.self, forKey: .workspace))
        case "Accounts":
            self = .accounts(try container.decode([MxrIPCAccountSummary].self, forKey: .accounts))
        case "Envelopes":
            self = .envelopes(try container.decode([MxrIPCEnvelope].self, forKey: .envelopes))
        case "Threads":
            self = .threads(try container.decode([MxrIPCThread].self, forKey: .threads))
        case "Thread":
            self = .thread(try MxrIPCThreadDetail(from: decoder))
        case "Body":
            self = .body(try container.decode(MxrIPCMessageBody.self, forKey: .body))
        case "Labels":
            self = .labels(try container.decode([MxrIPCLabel].self, forKey: .labels))
        case "Label":
            self = .label(try container.decode(MxrIPCLabel.self, forKey: .label))
        case "SystemMailboxCounts":
            self = .systemMailboxCounts(try container.decode([MxrIPCSystemMailboxCount].self, forKey: .mailboxes))
        case "Count":
            self = .count(try container.decode(UInt32.self, forKey: .count))
        case "SearchResults":
            self = .searchResults(try MxrIPCSearchResults(from: decoder))
        case "ArchiveOperation":
            self = .archiveOperation(try container.decode(MxrArchiveOperation.self, forKey: .operation))
        case "Jobs":
            self = .jobs(try container.decode([MxrJob].self, forKey: .jobs))
        case "Job":
            self = .job(try container.decode(MxrJob.self, forKey: .job))
        case "AttachmentTransferMetadata":
            self = .attachmentTransferMetadata(try container.decode(MxrAttachmentTransferMeta.self, forKey: .metadata))
        case "AttachmentChunk":
            self = .attachmentChunk(try container.decode(MxrAttachmentChunk.self, forKey: .chunk))
        case "EventChanges":
            self = .eventChanges(try MxrLiveChangesResponse(from: decoder))
        case "CalendarEvents":
            self = .calendarEvents(try container.decode([MxrCalendarEvent].self, forKey: .events))
        case "CalendarIcs":
            self = .calendarIcs(try MxrCalendarIcsResponse(from: decoder))
        case "CalDavStatus":
            self = .calDavStatus(try container.decode(MxrCalDavStatus.self, forKey: .status))
        case "CalDavEvents":
            self = .calDavEvents(try MxrCalDavEventsResponse(from: decoder))
        case "CalDavWrite":
            self = .calDavWrite(try container.decode(MxrCalDavWriteResult.self, forKey: .result))
        default:
            let object = (try? MxrJSONValue(from: decoder).objectValue) ?? ["kind": .string(kind)]
            self = .raw(kind: kind, fields: object)
        }
    }

    public func encode(to encoder: Encoder) throws {
        switch self {
        case .ack:
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Ack", forKey: .kind)
        case .authenticated:
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Authenticated", forKey: .kind)
        case .pong:
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Pong", forKey: .kind)
        case .daemonIdentity(let value):
            try encodeTagged(kind: "DaemonIdentity", value: value, to: encoder)
        case .status(let value):
            try encodeTagged(kind: "Status", value: value, to: encoder)
        case .archiveWorkspace(let workspace):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("ArchiveWorkspace", forKey: .kind)
            try container.encode(workspace, forKey: .workspace)
        case .accounts(let accounts):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Accounts", forKey: .kind)
            try container.encode(accounts, forKey: .accounts)
        case .envelopes(let envelopes):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Envelopes", forKey: .kind)
            try container.encode(envelopes, forKey: .envelopes)
        case .threads(let threads):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Threads", forKey: .kind)
            try container.encode(threads, forKey: .threads)
        case .thread(let detail):
            try encodeTagged(kind: "Thread", value: detail, to: encoder)
        case .body(let body):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Body", forKey: .kind)
            try container.encode(body, forKey: .body)
        case .labels(let labels):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Labels", forKey: .kind)
            try container.encode(labels, forKey: .labels)
        case .label(let label):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Label", forKey: .kind)
            try container.encode(label, forKey: .label)
        case .systemMailboxCounts(let mailboxes):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("SystemMailboxCounts", forKey: .kind)
            try container.encode(mailboxes, forKey: .mailboxes)
        case .count(let count):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Count", forKey: .kind)
            try container.encode(count, forKey: .count)
        case .searchResults(let results):
            try encodeTagged(kind: "SearchResults", value: results, to: encoder)
        case .archiveOperation(let operation):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("ArchiveOperation", forKey: .kind)
            try container.encode(operation, forKey: .operation)
        case .jobs(let jobs):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Jobs", forKey: .kind)
            try container.encode(jobs, forKey: .jobs)
        case .job(let job):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("Job", forKey: .kind)
            try container.encode(job, forKey: .job)
        case .attachmentTransferMetadata(let metadata):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("AttachmentTransferMetadata", forKey: .kind)
            try container.encode(metadata, forKey: .metadata)
        case .attachmentChunk(let chunk):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("AttachmentChunk", forKey: .kind)
            try container.encode(chunk, forKey: .chunk)
        case .eventChanges(let changes):
            try encodeTagged(kind: "EventChanges", value: changes, to: encoder)
        case .calendarEvents(let events):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("CalendarEvents", forKey: .kind)
            try container.encode(events, forKey: .events)
        case .calendarIcs(let payload):
            try encodeTagged(kind: "CalendarIcs", value: payload, to: encoder)
        case .calDavStatus(let status):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("CalDavStatus", forKey: .kind)
            try container.encode(status, forKey: .status)
        case .calDavEvents(let payload):
            try encodeTagged(kind: "CalDavEvents", value: payload, to: encoder)
        case .calDavWrite(let result):
            var container = encoder.container(keyedBy: KindKey.self)
            try container.encode("CalDavWrite", forKey: .kind)
            try container.encode(result, forKey: .result)
        case .raw(let kind, var fields):
            fields["kind"] = .string(kind)
            var single = encoder.singleValueContainer()
            try single.encode(fields)
        }
    }

    private func encodeTagged<T: Encodable>(kind: String, value: T, to encoder: Encoder) throws {
        let data = try MxrJSON.makeEncoder().encode(value)
        var fields = try MxrJSON.makeDecoder().decode([String: MxrJSONValue].self, from: data)
        fields["kind"] = .string(kind)
        var single = encoder.singleValueContainer()
        try single.encode(fields)
    }
}
