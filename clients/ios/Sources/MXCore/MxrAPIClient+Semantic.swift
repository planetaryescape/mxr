import Foundation

extension MxrAPIClient {
    public func fetchSemanticSnapshot() async throws -> MxrSemanticSnapshot {
        let env: MxrSemanticSnapshotEnvelope = try await get("/api/v1/platform/semantic/status")
        return env.snapshot
    }

    public func setSemanticEnabled(_ enabled: Bool) async throws {
        struct Body: Encodable { let enabled: Bool }
        _ = try await postRawData("/api/v1/platform/semantic/enable", body: Body(enabled: enabled))
    }

    public func backfillSemantic() async throws {
        struct Empty: Encodable {}
        _ = try await postRawData("/api/v1/platform/semantic/backfill", body: Empty())
    }

    public func reindexSemantic() async throws {
        struct Empty: Encodable {}
        _ = try await postRawData("/api/v1/platform/semantic/reindex", body: Empty())
    }

    public func installSemanticProfile(_ profile: MxrSemanticProfile) async throws {
        struct Body: Encodable { let profile: String }
        _ = try await postRawData("/api/v1/platform/semantic/profiles/install", body: Body(profile: profile.rawValue))
    }

    public func useSemanticProfile(_ profile: MxrSemanticProfile) async throws {
        struct Body: Encodable { let profile: String }
        _ = try await postRawData("/api/v1/platform/semantic/profiles/use", body: Body(profile: profile.rawValue))
    }

    public func fetchEventCategories() async throws -> [String] {
        let env: MxrEventCategoriesEnvelope = try await get("/api/v1/admin/events/categories")
        return env.categories
    }
}
