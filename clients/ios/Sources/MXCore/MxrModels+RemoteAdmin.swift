import Foundation
import MxrCore

public struct MxrAdminClient: Codable, Sendable, Identifiable, Hashable {
    public let client_id: String
    public let name: String
    public let capabilities: [String]
    public let created_at: Int64
    public let expires_at: Int64
    public let revoked_at: Int64?

    public var id: String { client_id }
    public var createdAt: Date { Date(timeIntervalSince1970: TimeInterval(created_at)) }
    public var expiresAt: Date { Date(timeIntervalSince1970: TimeInterval(expires_at)) }

    public init(client_id: String, name: String, capabilities: [String], created_at: Int64, expires_at: Int64, revoked_at: Int64? = nil) {
        self.client_id = client_id
        self.name = name
        self.capabilities = capabilities
        self.created_at = created_at
        self.expires_at = expires_at
        self.revoked_at = revoked_at
    }

    public func isActive(at now: Date = Date()) -> Bool {
        revoked_at == nil && TimeInterval(expires_at) > now.timeIntervalSince1970
    }

    public var displayName: String {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? client_id : trimmed
    }
}

public struct MxrAdminPairing: Codable, Sendable, Identifiable, Hashable {
    public let request_id: String
    public let name: String
    public let challenge: String
    public let capabilities: [String]
    public let expires_at: Int64
    public let approved: Bool
    public let failed_attempts: UInt32

    public var id: String { request_id }
    public var expiresAt: Date { Date(timeIntervalSince1970: TimeInterval(expires_at)) }

    public init(request_id: String, name: String, challenge: String, capabilities: [String], expires_at: Int64, approved: Bool, failed_attempts: UInt32) {
        self.request_id = request_id
        self.name = name
        self.challenge = challenge
        self.capabilities = capabilities
        self.expires_at = expires_at
        self.approved = approved
        self.failed_attempts = failed_attempts
    }
}

public struct MxrAdminBrowserApproval: Codable, Sendable, Identifiable, Hashable {
    public let request_id: String
    public let code: String
    public let device_name: String
    public let approved: Bool
    public let created_at: Int64
    public let expires_at: Int64

    public var id: String { request_id }
    public var expiresAt: Date { Date(timeIntervalSince1970: TimeInterval(expires_at)) }

    public init(request_id: String, code: String, device_name: String, approved: Bool, created_at: Int64, expires_at: Int64) {
        self.request_id = request_id
        self.code = code
        self.device_name = device_name
        self.approved = approved
        self.created_at = created_at
        self.expires_at = expires_at
    }
}

public struct MxrAdminPasskey: Codable, Sendable, Identifiable, Hashable {
    public let credential_id: String
    public let user_id: String
    public let name: String
    public let aaguid: String
    public let device_type: String
    public let backed_up: Bool
    public let transports: [String]
    public let created_at: Int64
    public let last_used_at: Int64?

    public var id: String { credential_id }
    public var createdAt: Date { Date(timeIntervalSince1970: TimeInterval(created_at)) }
    public var lastUsedAt: Date? { last_used_at.map { Date(timeIntervalSince1970: TimeInterval($0)) } }

    public init(credential_id: String, user_id: String, name: String, aaguid: String, device_type: String, backed_up: Bool, transports: [String], created_at: Int64, last_used_at: Int64?) {
        self.credential_id = credential_id
        self.user_id = user_id
        self.name = name
        self.aaguid = aaguid
        self.device_type = device_type
        self.backed_up = backed_up
        self.transports = transports
        self.created_at = created_at
        self.last_used_at = last_used_at
    }
}

public struct MxrRemoteAdminOverview: Codable, Sendable {
    public let self_client_id: String?
    public let devices: [MxrAdminClient]
    public let access_keys: [MxrAdminClient]
    public let pairings: [MxrAdminPairing]
    public let browser_approvals: [MxrAdminBrowserApproval]
    public let passkeys: [MxrAdminPasskey]

    public init(self_client_id: String?, devices: [MxrAdminClient], access_keys: [MxrAdminClient], pairings: [MxrAdminPairing], browser_approvals: [MxrAdminBrowserApproval], passkeys: [MxrAdminPasskey]) {
        self.self_client_id = self_client_id
        self.devices = devices
        self.access_keys = access_keys
        self.pairings = pairings
        self.browser_approvals = browser_approvals
        self.passkeys = passkeys
    }

    enum CodingKeys: String, CodingKey {
        case self_client_id, devices, access_keys, pairings, browser_approvals, passkeys
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self_client_id = try c.decodeIfPresent(String.self, forKey: .self_client_id)
        devices = try c.decodeIfPresent([MxrAdminClient].self, forKey: .devices) ?? []
        access_keys = try c.decodeIfPresent([MxrAdminClient].self, forKey: .access_keys) ?? []
        pairings = try c.decodeIfPresent([MxrAdminPairing].self, forKey: .pairings) ?? []
        browser_approvals = try c.decodeIfPresent([MxrAdminBrowserApproval].self, forKey: .browser_approvals) ?? []
        passkeys = try c.decodeIfPresent([MxrAdminPasskey].self, forKey: .passkeys) ?? []
    }

    public func activeDevices(at now: Date = Date()) -> [MxrAdminClient] {
        devices.filter { $0.isActive(at: now) }
    }

    public func activeKeys(at now: Date = Date()) -> [MxrAdminClient] {
        access_keys.filter { $0.isActive(at: now) }
    }

    public func openPairings(at now: Date = Date()) -> [MxrAdminPairing] {
        pairings.filter { !$0.approved && TimeInterval($0.expires_at) > now.timeIntervalSince1970 }
    }

    public func openBrowserApprovals(at now: Date = Date()) -> [MxrAdminBrowserApproval] {
        browser_approvals.filter { !$0.approved && TimeInterval($0.expires_at) > now.timeIntervalSince1970 }
    }
}

public struct MxrCreatedAccessKey: Codable, Sendable {
    public let client: MxrAdminClient
    public let access_key: String
}

public struct MxrAdminClientPreview: Codable, Sendable {
    public let client: MxrAdminClient
    public let dry_run: Bool
}

public struct MxrAdminPairingPreview: Codable, Sendable {
    public let pairing: MxrAdminPairing
    public let dry_run: Bool
}

public struct MxrAdminBrowserApprovalResult: Codable, Sendable {
    public let approval: MxrAdminBrowserApproval
}

public struct MxrDeliveryScanSummary: Codable, Sendable, Equatable {
    public let scanned: Int
    public let created: Int
    public let updated: Int
    public let shortlisted: Int
    public let model_calls: Int
    public let dry_run: Bool

    public init(scanned: Int, created: Int, updated: Int, shortlisted: Int, model_calls: Int, dry_run: Bool) {
        self.scanned = scanned
        self.created = created
        self.updated = updated
        self.shortlisted = shortlisted
        self.model_calls = model_calls
        self.dry_run = dry_run
    }

    enum CodingKeys: String, CodingKey {
        case scanned, created, updated, shortlisted, model_calls, dry_run
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        scanned = try c.decodeIfPresent(Int.self, forKey: .scanned) ?? 0
        created = try c.decodeIfPresent(Int.self, forKey: .created) ?? 0
        updated = try c.decodeIfPresent(Int.self, forKey: .updated) ?? 0
        shortlisted = try c.decodeIfPresent(Int.self, forKey: .shortlisted) ?? 0
        model_calls = try c.decodeIfPresent(Int.self, forKey: .model_calls) ?? 0
        dry_run = try c.decodeIfPresent(Bool.self, forKey: .dry_run) ?? false
    }
}

public struct MxrDeliveryScanEnvelope: Codable, Sendable {
    public let summary: MxrDeliveryScanSummary
}
