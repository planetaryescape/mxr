import Foundation

extension MxrAPIClient {
    public func fetchAccountDetails() async throws -> [MxrAccountDetail] {
        let env: MxrAccountDetailsEnvelope = try await get("/api/v1/platform/accounts")
        return env.accounts
    }

    public func fetchRemoteReady() async throws -> MxrRemoteReadyResponse {
        try await get("/api/v1/remote/ready")
    }

    public func testAccount(_ config: MxrAccountConfigInput) async throws -> MxrAccountOperationResult {
        let env: MxrAccountOperationEnvelope = try await post("/api/v1/platform/accounts/test", body: config)
        return env.result
    }

    public func upsertAccount(_ config: MxrAccountConfigInput) async throws -> MxrAccountOperationResult {
        let env: MxrAccountOperationEnvelope = try await post("/api/v1/platform/accounts/upsert", body: config)
        return env.result
    }

    public func repairAccount(_ config: MxrAccountConfigInput) async throws -> MxrAccountOperationResult {
        let env: MxrAccountOperationEnvelope = try await post("/api/v1/platform/accounts/repair", body: config)
        return env.result
    }

    public func setDefaultAccount(key: String) async throws -> MxrAccountOperationResult {
        struct Body: Encodable { let key: String }
        let env: MxrAccountOperationEnvelope = try await post("/api/v1/platform/accounts/default", body: Body(key: key))
        return env.result
    }

    public func disableAccount(key: String) async throws -> MxrAccountOperationResult {
        struct Empty: Encodable {}
        let env: MxrAccountOperationEnvelope = try await post(segments: ["api", "v1", "platform", "accounts", key, "disable"], body: Empty())
        return env.result
    }

    public func setAccountIdentity(key: String, color: String, tag: String) async throws -> MxrAccountOperationResult {
        struct Body: Encodable {
            let color: String
            let tag: String
            let dry_run: Bool
        }
        let env: MxrAccountOperationEnvelope = try await post(
            segments: ["api", "v1", "platform", "accounts", key, "identity"],
            body: Body(color: color, tag: tag, dry_run: false)
        )
        return env.result
    }

    public func removeAccount(key: String, purgeLocalData: Bool, dryRun: Bool) async throws -> MxrAccountOperationResult {
        let data = try await delete(
            segments: ["api", "v1", "platform", "accounts", key],
            query: [
                URLQueryItem(name: "purge_local_data", value: purgeLocalData ? "true" : "false"),
                URLQueryItem(name: "dry_run", value: dryRun ? "true" : "false")
            ]
        )
        do {
            return try MxrJSON.makeDecoder().decode(MxrAccountOperationEnvelope.self, from: data).result
        } catch {
            throw MxrAPIError.decodingFailed(error.localizedDescription)
        }
    }

    public func startAuthSession(_ config: MxrAccountConfigInput, reauthorize: Bool) async throws -> MxrAuthSession {
        struct Body: Encodable {
            let account: MxrAccountConfigInput
            let reauthorize: Bool
            let flow: String
        }
        let env: MxrAuthSessionEnvelope = try await post(
            "/api/v1/platform/auth/sessions/start",
            body: Body(account: config, reauthorize: reauthorize, flow: config.authFlow)
        )
        return env.session
    }

    public func fetchAuthSession(id: String) async throws -> MxrAuthSession {
        let env: MxrAuthSessionEnvelope = try await get(segments: ["api", "v1", "platform", "auth", "sessions", id])
        return env.session
    }

    public func completeAuthSession(id: String) async throws -> MxrAuthSession {
        struct Body: Encodable { let save_account: Bool }
        let env: MxrAuthSessionEnvelope = try await post(
            segments: ["api", "v1", "platform", "auth", "sessions", id, "complete"],
            body: Body(save_account: true)
        )
        return env.session
    }

    public func cancelAuthSession(id: String) async throws {
        struct Empty: Encodable {}
        let _: MxrAuthSessionEnvelope = try await post(segments: ["api", "v1", "platform", "auth", "sessions", id, "cancel"], body: Empty())
    }

    public func fetchAccountAddresses(accountID: String) async throws -> [MxrAccountAddressItem] {
        let env: MxrAccountAddressesEnvelope = try await get(segments: ["api", "v1", "platform", "accounts", accountID, "addresses"])
        return env.addresses
    }

    public func addAccountAddress(accountID: String, email: String) async throws {
        struct Body: Encodable {
            let email: String
            let primary: Bool
        }
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post(segments: ["api", "v1", "platform", "accounts", accountID, "addresses"], body: Body(email: email, primary: false))
    }

    public func removeAccountAddress(accountID: String, email: String) async throws {
        struct Body: Encodable { let email: String }
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post(segments: ["api", "v1", "platform", "accounts", accountID, "addresses", "remove"], body: Body(email: email))
    }

    public func setPrimaryAccountAddress(accountID: String, email: String) async throws {
        struct Body: Encodable { let email: String }
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post(segments: ["api", "v1", "platform", "accounts", accountID, "addresses", "primary"], body: Body(email: email))
    }

    public func countAccountLabels(accountID: String) async throws -> Int {
        let mailbox = try await fetchMailbox(lensKind: "inbox", accountID: accountID, limit: 1)
        return mailbox.sidebar?.sections.first(where: { $0.id == "labels" })?.items.count ?? 0
    }
}
