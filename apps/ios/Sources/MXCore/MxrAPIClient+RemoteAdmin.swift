import Foundation

extension MxrAPIClient {
    public func fetchRemoteAdminOverview() async throws -> MxrRemoteAdminOverview {
        try await get("/api/v1/remote/admin/overview")
    }

    public func createAccessKey(name: String, capabilities: [String]) async throws -> MxrCreatedAccessKey {
        struct Body: Encodable { let name: String; let capabilities: [String] }
        return try await post("/api/v1/remote/admin/keys", body: Body(name: name, capabilities: capabilities))
    }

    public func revokeRemoteClient(id: String, dryRun: Bool) async throws -> MxrAdminClientPreview {
        try await post(segments: ["api", "v1", "remote", "admin", "clients", id, "revoke"], body: MxrDryRunBody(dry_run: dryRun))
    }

    public func approvePairing(id: String, dryRun: Bool) async throws -> MxrAdminPairingPreview {
        try await post(segments: ["api", "v1", "remote", "admin", "pairings", id, "approve"], body: MxrDryRunBody(dry_run: dryRun))
    }

    public func rejectPairing(id: String) async throws {
        let _: MxrAdminOkResponse = try await post(segments: ["api", "v1", "remote", "admin", "pairings", id, "reject"], body: MxrEmptyBody())
    }

    public func approveBrowserSignIn(id: String) async throws -> MxrAdminBrowserApprovalResult {
        try await post(segments: ["api", "v1", "remote", "admin", "browser-approvals", id, "approve"], body: MxrEmptyBody())
    }

    public func rejectBrowserSignIn(id: String) async throws {
        let _: MxrAdminOkResponse = try await post(segments: ["api", "v1", "remote", "admin", "browser-approvals", id, "reject"], body: MxrEmptyBody())
    }

    public func removePasskey(id: String) async throws {
        try await delete(segments: ["api", "v1", "remote", "admin", "passkeys", id])
    }

    public func scanDeliveries(sinceDays: Int?, dryRun: Bool) async throws -> MxrDeliveryScanSummary {
        struct Body: Encodable { let since_days: Int?; let dry_run: Bool }
        let env: MxrDeliveryScanEnvelope = try await post("/api/v1/mail/deliveries/scan", body: Body(since_days: sinceDays, dry_run: dryRun))
        return env.summary
    }
}

struct MxrDryRunBody: Encodable {
    let dry_run: Bool
}

struct MxrAdminOkResponse: Decodable {
    let ok: Bool?
}
