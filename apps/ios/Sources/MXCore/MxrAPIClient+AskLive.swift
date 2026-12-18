import Foundation

extension MxrAPIClient {
    public func fetchAskModels() async throws -> MxrAskModels {
        let env: MxrAskModelsEnvelope = try await get("/api/v1/mail/assistant/models")
        return env.models
    }

    public func setAskModel(_ id: String) async throws -> MxrAskModels {
        struct Body: Encodable { let model: String }
        let env: MxrAskModelChangeEnvelope = try await post("/api/v1/mail/assistant/model", body: Body(model: id))
        return env.change.models
    }

    public func fetchAskStepRows(conversationID: String, callID: String, seq: Int64) async throws -> MxrAskStepRows {
        try await get(
            segments: ["api", "v1", "mail", "assistant", "conversations", conversationID, "steps", callID, "rows"],
            query: [URLQueryItem(name: "seq", value: String(seq))]
        )
    }

    public func fetchThreadPreview(threadID: String) async throws -> MxrThreadPreview? {
        struct Body: Encodable { let thread_ids: [String] }
        let env: MxrThreadPreviewsEnvelope = try await post("/api/v1/mail/threads/previews", body: Body(thread_ids: [threadID]))
        return env.previews.first
    }

    public func fetchPersonPreview(person: String, accountID: String?) async throws -> MxrPersonPageData {
        var query = [
            URLQueryItem(name: "person", value: person),
            URLQueryItem(name: "conversation", value: "false")
        ]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrPersonPageEnvelope = try await get("/api/v1/mail/people/page", query: query)
        return env.page
    }
}
