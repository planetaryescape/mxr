import Foundation

public struct MxrHealthResponse: Codable, Sendable, Equatable {
    public let service: String
    public let protocol_version: Int
    public let min_protocol_version: Int
    public let profile_id: String?

    public init(
        service: String,
        protocol_version: Int,
        min_protocol_version: Int,
        profile_id: String? = nil
    ) {
        self.service = service
        self.protocol_version = protocol_version
        self.min_protocol_version = min_protocol_version
        self.profile_id = profile_id
    }
}

public struct MxrRemoteReadyResponse: Codable, Sendable, Equatable {
    public let protocol_version: Int
    public let min_protocol_version: Int
    public let host_id: String
    public let workspace: MxrWorkspaceIdentity
    public let client_id: String
    public let capabilities: [String]
    public let accepting_mail: Bool
    public let shutdown_deadline_at: Date?
    public let boot_id: String?
    public let web_enabled: Bool?

    enum CodingKeys: String, CodingKey {
        case protocol_version, min_protocol_version, host_id, workspace, client_id
        case capabilities, accepting_mail, shutdown_deadline_at, boot_id, web_enabled
    }

    public init(
        protocol_version: Int,
        min_protocol_version: Int,
        host_id: String,
        workspace: MxrWorkspaceIdentity,
        client_id: String,
        capabilities: [String],
        accepting_mail: Bool,
        shutdown_deadline_at: Date? = nil,
        boot_id: String? = nil,
        web_enabled: Bool? = nil
    ) {
        self.protocol_version = protocol_version
        self.min_protocol_version = min_protocol_version
        self.host_id = host_id
        self.workspace = workspace
        self.client_id = client_id
        self.capabilities = capabilities
        self.accepting_mail = accepting_mail
        self.shutdown_deadline_at = shutdown_deadline_at
        self.boot_id = boot_id
        self.web_enabled = web_enabled
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        protocol_version = try container.decodeIfPresent(Int.self, forKey: .protocol_version) ?? 38
        min_protocol_version = try container.decodeIfPresent(Int.self, forKey: .min_protocol_version) ?? MxrProtocol.minSupportedVersion
        host_id = try container.decodeIfPresent(String.self, forKey: .host_id) ?? ""
        workspace = try container.decode(MxrWorkspaceIdentity.self, forKey: .workspace)
        client_id = try container.decodeIfPresent(String.self, forKey: .client_id) ?? ""
        capabilities = try container.decodeIfPresent([String].self, forKey: .capabilities) ?? []
        accepting_mail = try container.decodeIfPresent(Bool.self, forKey: .accepting_mail) ?? true
        shutdown_deadline_at = try container.decodeIfPresent(Date.self, forKey: .shutdown_deadline_at)
        boot_id = try container.decodeIfPresent(String.self, forKey: .boot_id)
        web_enabled = try container.decodeIfPresent(Bool.self, forKey: .web_enabled)
    }
}

public struct MxrAdminStatusResponse: Codable, Sendable, Equatable {
    public let uptime_secs: UInt64?
    public let accounts: [String]?
    public let total_messages: UInt64?
    public let protocol_version: Int?
    public let is_demo: Bool?

    public init(
        uptime_secs: UInt64? = nil,
        accounts: [String]? = nil,
        total_messages: UInt64? = nil,
        protocol_version: Int? = nil,
        is_demo: Bool? = nil
    ) {
        self.uptime_secs = uptime_secs
        self.accounts = accounts
        self.total_messages = total_messages
        self.protocol_version = protocol_version
        self.is_demo = is_demo
    }
}

public struct MxrAccountsEnvelope: Codable, Sendable, Equatable {
    public let accounts: [MxrAccountSummary]

    public init(accounts: [MxrAccountSummary]) {
        self.accounts = accounts
    }
}

public struct MxrAccountIdentity: Codable, Sendable, Equatable, Hashable {
    public let color: String?
    public let tag: String?

    public init(color: String? = nil, tag: String? = nil) {
        self.color = color
        self.tag = tag
    }
}

public struct MxrAccountSummary: Codable, Sendable, Identifiable, Equatable, Hashable {
    public let id: String
    public let name: String
    public let email: String
    public let provider: String?
    public let tag: String?
    public let color_slot: String?
    public let enabled: Bool

    enum CodingKeys: String, CodingKey {
        case id, account_id, name, display_name, email, address, provider, provider_kind, tag, color_slot, slot, identity, enabled
    }

    public init(
        id: String,
        name: String,
        email: String,
        provider: String? = nil,
        tag: String? = nil,
        color_slot: String? = nil,
        enabled: Bool = true
    ) {
        self.id = id
        self.name = name
        self.email = email
        self.provider = provider
        self.tag = tag
        self.color_slot = color_slot
        self.enabled = enabled
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decodeIfPresent(String.self, forKey: .id)
            ?? container.decodeIfPresent(String.self, forKey: .account_id)
            ?? UUID().uuidString
        let rawEmail = try container.decodeIfPresent(String.self, forKey: .email)
            ?? container.decodeIfPresent(String.self, forKey: .address)
            ?? ""
        email = rawEmail
        name = try container.decodeIfPresent(String.self, forKey: .name)
            ?? container.decodeIfPresent(String.self, forKey: .display_name)
            ?? rawEmail
        provider = try container.decodeIfPresent(String.self, forKey: .provider_kind)
            ?? container.decodeIfPresent(String.self, forKey: .provider)
        let identity = try container.decodeIfPresent(MxrAccountIdentity.self, forKey: .identity)
        let topTag = try container.decodeIfPresent(String.self, forKey: .tag)
        let topSlot = try container.decodeIfPresent(String.self, forKey: .color_slot)
        let altSlot = try container.decodeIfPresent(String.self, forKey: .slot)
        tag = identity?.tag ?? topTag
        color_slot = identity?.color ?? topSlot ?? altSlot
        enabled = try container.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(id, forKey: .id)
        try container.encode(name, forKey: .name)
        try container.encode(email, forKey: .email)
        try container.encodeIfPresent(provider, forKey: .provider)
        try container.encodeIfPresent(tag, forKey: .tag)
        try container.encodeIfPresent(color_slot, forKey: .color_slot)
        try container.encode(enabled, forKey: .enabled)
    }

    public var shortTag: String {
        if let tag, !tag.isEmpty { return tag }
        let base = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if let first = base.first { return String(first).uppercased() }
        return "M"
    }
}

public struct MxrAddress: Codable, Sendable, Equatable, Hashable {
    public let name: String?
    public let email: String

    public init(name: String? = nil, email: String) {
        self.name = name
        self.email = email
    }

    public var displayName: String {
        if let name, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return name
        }
        return email
    }
}

public enum MxrRemoteCapability {
    public static let read = "mail_read"
    public static let send = "mail_send"
    public static let triage = "mail_triage"
    public static let ai = "mail_ai"
    public static let admin = "remote_admin"

    public static let mailOrder = [read, send, triage, ai]
    public static let browserApprovalRequirements = [read, send, triage, ai]

    public static func plainName(_ capability: String) -> String {
        switch capability {
        case read: return "Read"
        case send: return "Send"
        case triage: return "Triage"
        case ai: return "Drafts and summaries"
        case admin: return "Manage this computer"
        default: return capability.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }

    public static func grantFlag(_ capability: String) -> String {
        switch capability {
        case read: return "--allow-read"
        case send: return "--allow-send"
        case triage: return "--allow-triage"
        case ai: return "--allow-ai"
        case admin: return "--allow-admin"
        default: return "--allow-\(capability.replacingOccurrences(of: "_", with: "-"))"
        }
    }

    public static func grantCommand(clientID: String?, capability: String) -> String {
        let target = clientID
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .flatMap { $0.isEmpty ? nil : $0 } ?? "<client-id>"
        return "mxr serve clients grant \(target) \(grantFlag(capability)) --confirm"
    }

    public static func keyCreationChoices(own: [String]) -> [String] {
        mailOrder.filter { own.contains($0) }
    }

    public static func keyCreationRequest(selected: Set<String>, own: [String]) -> [String] {
        let allowed = keyCreationChoices(own: own)
        return allowed.filter { $0 == read || selected.contains($0) }
    }

    public static func canApproveBrowserSignIn(own: [String]) -> Bool {
        browserApprovalRequirements.allSatisfy { own.contains($0) }
    }
}

public struct MxrPermissionRequired: Sendable, Equatable, Hashable, Identifiable {
    public let capability: String
    public let grantCommand: String?
    public let message: String
    public let operation: String?

    public var id: String { "\(capability)|\(operation ?? "")" }

    public init(capability: String, grantCommand: String?, message: String, operation: String? = nil) {
        self.capability = capability
        self.grantCommand = grantCommand
        self.message = message
        self.operation = operation
    }

    public var plainName: String { MxrRemoteCapability.plainName(capability) }

    public func command(clientID: String?) -> String {
        if let grantCommand, !grantCommand.isEmpty { return grantCommand }
        return MxrRemoteCapability.grantCommand(clientID: clientID, capability: capability)
    }

    public static func fromMessage(_ message: String) -> MxrPermissionRequired? {
        guard let range = message.range(
            of: #"mxr serve clients grant \S+ --allow-[a-z-]+ --confirm"#,
            options: .regularExpression
        ) else {
            return nil
        }
        let command = String(message[range])
        let flags: [(String, String)] = [
            MxrRemoteCapability.read,
            MxrRemoteCapability.send,
            MxrRemoteCapability.triage,
            MxrRemoteCapability.ai,
            MxrRemoteCapability.admin
        ].map { (MxrRemoteCapability.grantFlag($0), $0) }
        guard let capability = flags.first(where: { command.contains(" \($0.0) ") })?.1 else { return nil }
        return MxrPermissionRequired(capability: capability, grantCommand: command, message: message)
    }

    public static func parse(status: Int, data: Data, decoder: JSONDecoder) -> MxrPermissionRequired? {
        guard status == 403,
              let payload = try? decoder.decode(MxrPermissionErrorPayload.self, from: data),
              payload.code == "remote_grant_required" else { return nil }
        let capability = payload.details?.missing_capabilities?.first ?? MxrRemoteCapability.triage
        return MxrPermissionRequired(
            capability: capability,
            grantCommand: payload.details?.grant_command,
            message: payload.error,
            operation: payload.details?.operation
        )
    }
}

private struct MxrPermissionErrorPayload: Decodable {
    let error: String
    let code: String?
    let details: Details?

    struct Details: Decodable {
        let operation: String?
        let missing_capabilities: [String]?
        let client_id: String?
        let grant_command: String?
    }
}

public struct MxrCalendarEvent: Codable, Sendable, Equatable, Hashable, Identifiable {
    public let id: String
    public let account_id: String
    public let message_id: String
    public let thread_id: String
    public let source_kind: String
    public let event_kind: String
    public let stage: String
    public let title: String
    public let starts_at_utc: Int64?
    public let ends_at_utc: Int64?
    public let starts_at_text: String?
    public let ends_at_text: String?
    public let tzid: String?
    public let all_day: Bool
    public let location_or_url: String?
    public let organizer: String?
    public let confirmation_ref: String?
    public let needs_rsvp: Bool
    public let confidence: Double
    public let uid: String
    public let caldav_href: String?
    public let caldav_etag: String?
    public let created_at: Int64
    public let updated_at: Int64
}

public struct MxrCalendarEventsResponse: Codable, Sendable, Equatable {
    public let events: [MxrCalendarEvent]
}

public struct MxrCalendarIcsResponse: Codable, Sendable, Equatable {
    public let ics: String
    public let filename: String
}

public struct MxrCalDavConnection: Codable, Sendable, Equatable {
    public let url: String
    public let username: String
    public let password: String

    public init(url: String, username: String, password: String) {
        self.url = url
        self.username = username
        self.password = password
    }
}

public struct MxrCalDavStatus: Codable, Sendable, Equatable {
    public let connected: Bool
    public let url: String?
    public let host: String?
    public let username: String?
    public let synced_events: UInt32
}

public struct MxrCalDavStatusResponse: Codable, Sendable, Equatable {
    public let status: MxrCalDavStatus
}

public struct MxrCalDavEvent: Codable, Sendable, Equatable, Identifiable {
    public var id: String { "\(uid)::\(recurrence_id ?? href)" }
    public let uid: String
    public let href: String
    public let etag: String?
    public let title: String
    public let starts_at_utc: Int64?
    public let ends_at_utc: Int64?
    public let starts_at_text: String?
    public let ends_at_text: String?
    public let tzid: String?
    public let all_day: Bool
    public let location: String?
    public let description: String?
    public let organizer: String?
    public let status: String?
    public let recurrence_id: String?
    public let rrule: String?
}

public struct MxrCalDavEventsResponse: Codable, Sendable, Equatable {
    public let events: [MxrCalDavEvent]
    public let connected: Bool
    public let host: String?
}

public struct MxrCalDavWriteResult: Codable, Sendable, Equatable {
    public let message_id: String
    public let action: String
    public let dry_run: Bool
    public let uid: String
    public let title: String
    public let stage: String
    public let source_kind: String
    public let target_url: String
    public let href: String?
    public let etag: String?
    public let created: Bool
    public let ics_bytes: UInt64
    public let warnings: [String]
}

public struct MxrCalDavWriteResponse: Codable, Sendable, Equatable {
    public let result: MxrCalDavWriteResult
}
