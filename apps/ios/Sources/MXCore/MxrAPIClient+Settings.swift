import Foundation

extension MxrAPIClient {
    public func fetchSignatures() async throws -> [MxrSignature] {
        let env: MxrSignaturesEnvelope = try await get("/api/v1/mail/signatures")
        return env.signatures
    }

    public func fetchSignatureDefaults() async throws -> [MxrSignatureDefault] {
        let env: MxrSignatureDefaultsEnvelope = try await get("/api/v1/mail/signature-defaults")
        return env.defaults
    }

    public func saveSignature(name: String, body: String) async throws {
        struct Body: Encodable {
            let name: String
            let body: String
        }
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post("/api/v1/mail/signatures", body: Body(name: name, body: body))
    }

    public func deleteSignature(name: String) async throws {
        try await delete(segments: ["api", "v1", "mail", "signatures", name])
    }

    public func setSignatureDefault(name: String, kind: MxrSignatureKind, accountID: String?) async throws {
        struct Body: Encodable {
            let name: String
            let kind: String
            let account_id: String?
        }
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post(
            "/api/v1/mail/signatures/default",
            body: Body(name: name, kind: kind.rawValue, account_id: accountID)
        )
    }

    public func clearSignatureDefault(kind: MxrSignatureKind, accountID: String?) async throws {
        struct Body: Encodable {
            let kind: String
            let account_id: String?
        }
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post(
            "/api/v1/mail/signatures/default/clear",
            body: Body(kind: kind.rawValue, account_id: accountID)
        )
    }

    public func fetchSnippets() async throws -> [MxrSnippet] {
        let env: MxrSnippetsEnvelope = try await get("/api/v1/mail/snippets")
        return env.snippets
    }

    public func saveSnippet(name: String, body: String, vars: [String]) async throws {
        struct Body: Encodable {
            let name: String
            let body: String
            let vars: [String]
        }
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post("/api/v1/mail/snippets", body: Body(name: name, body: body, vars: vars))
    }

    public func deleteSnippet(name: String) async throws {
        try await delete(segments: ["api", "v1", "mail", "snippets", name])
    }

    public func fetchChimeSettings() async throws -> MxrChimeSettings {
        let env: MxrChimesEnvelope = try await get("/api/v1/platform/notifications/chimes")
        return env.config
    }

    public func patchChimeSettings(_ patch: MxrChimePatch) async throws -> MxrChimeSettings {
        let env: MxrChimesEnvelope = try await post("/api/v1/platform/notifications/chimes", body: patch)
        return env.config
    }

    public func fetchVoiceProfile(accountID: String) async throws -> MxrVoiceProfile? {
        let env: MxrVoiceEnvelope = try await get(
            "/api/v1/platform/voice",
            query: [URLQueryItem(name: "account_id", value: accountID)]
        )
        return env.profile
    }

    public func rebuildVoiceProfile(accountID: String) async throws -> MxrVoiceProfile? {
        struct Empty: Encodable {}
        let env: MxrVoiceEnvelope = try await post(
            "/api/v1/platform/voice/rebuild",
            body: Empty(),
            query: [URLQueryItem(name: "account_id", value: accountID)]
        )
        return env.profile
    }

    public func fetchLlmStatus() async throws -> MxrLlmStatus {
        let env: MxrLlmStatusEnvelope = try await get("/api/v1/platform/llm/status")
        return env.status
    }

    public func fetchLlmConfig() async throws -> MxrLlmConfig {
        let env: MxrLlmConfigEnvelope = try await get("/api/v1/platform/llm/config")
        return env.config
    }

    public func saveLlmConfig(_ config: MxrLlmConfig) async throws -> MxrLlmConfig {
        let env: MxrLlmConfigEnvelope = try await post("/api/v1/platform/llm/config", body: config)
        return env.config
    }

    public func fetchComposeModels() async throws -> MxrModelChoices {
        let env: MxrModelChoicesEnvelope = try await get("/api/v1/mail/compose/models")
        return env.models
    }

    public func fetchMarginaliaStatus() async throws -> MxrMarginaliaStatus {
        let env: MxrMarginaliaStatusEnvelope = try await get("/api/v1/mail/reading/marginalia")
        return env.status
    }

    public func setMarginaliaConnection(url: String?, token: String?) async throws -> MxrMarginaliaStatus {
        struct Connection: Encodable {
            let url: String
            let token: String
        }
        struct Body: Encodable {
            let connection: Connection?

            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(connection, forKey: .connection)
            }

            enum CodingKeys: String, CodingKey { case connection }
        }
        let connection = url.flatMap { url in token.map { Connection(url: url, token: $0) } }
        let env: MxrMarginaliaStatusEnvelope = try await post("/api/v1/mail/reading/marginalia", body: Body(connection: connection))
        return env.status
    }

    public func syncMarginaliaHighlights() async throws -> MxrMarginaliaSync {
        struct Empty: Encodable {}
        let env: MxrMarginaliaSyncEnvelope = try await post("/api/v1/mail/reading/marginalia/highlights", body: Empty())
        return env.sync
    }

    public func sendReadingToMarginalia(itemKey: String, dryRun: Bool = false) async throws -> MxrMarginaliaSend {
        struct Body: Encodable {
            let dry_run: Bool
        }
        let encoded = itemKey.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? itemKey
        let env: MxrMarginaliaSendEnvelope = try await post(
            "/api/v1/mail/reading/items/\(encoded)/marginalia",
            body: Body(dry_run: dryRun)
        )
        return env.send
    }
}
