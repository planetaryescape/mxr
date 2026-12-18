import Foundation

extension MxrAPIClient {
    public func fetchAskAvailability() async throws -> MxrAskAvailability {
        let env: MxrAskAvailabilityEnvelope = try await get("/api/v1/mail/assistant/availability")
        return env.availability
    }

    public func fetchAskConversations(limit: Int = 50) async throws -> [MxrAskConversationSummary] {
        let env: MxrAskConversationsEnvelope = try await get(
            "/api/v1/mail/assistant/conversations",
            query: [URLQueryItem(name: "limit", value: String(limit))]
        )
        return env.conversations
    }

    public func fetchAskConversation(id: String) async throws -> MxrAskConversation {
        let env: MxrAskConversationEnvelope = try await get(segments: ["api", "v1", "mail", "assistant", "conversations", id])
        return env.conversation
    }

    public func sendAsk(message: String, conversationID: String?, view: String = "ask") async throws -> MxrAskConversation {
        struct Context: Encodable { let view: String }
        struct Body: Encodable {
            let conversation_id: String?
            let message: String
            let context: Context

            enum CodingKeys: String, CodingKey { case conversation_id, message, context }

            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encodeIfPresent(conversation_id, forKey: .conversation_id)
                try c.encode(message, forKey: .message)
                try c.encode(context, forKey: .context)
            }
        }
        let env: MxrAskConversationEnvelope = try await post(
            "/api/v1/mail/assistant/conversations",
            body: Body(conversation_id: conversationID, message: message, context: Context(view: view))
        )
        return env.conversation
    }

    public func decideAsk(conversationID: String, decisions: [MxrAskDecision]) async throws -> MxrAskConversation {
        struct Body: Encodable { let decisions: [MxrAskDecision] }
        let env: MxrAskConversationEnvelope = try await post(
            segments: ["api", "v1", "mail", "assistant", "conversations", conversationID, "decide"],
            body: Body(decisions: decisions)
        )
        return env.conversation
    }

    public func cancelAsk(conversationID: String) async throws -> MxrAskConversation {
        struct Empty: Encodable {}
        let env: MxrAskConversationEnvelope = try await post(
            segments: ["api", "v1", "mail", "assistant", "conversations", conversationID, "cancel"],
            body: Empty()
        )
        return env.conversation
    }

    public func setAskAutoApprove(conversationID: String, enabled: Bool) async throws -> MxrAskConversation {
        struct Body: Encodable { let enabled: Bool }
        let env: MxrAskConversationEnvelope = try await post(
            segments: ["api", "v1", "mail", "assistant", "conversations", conversationID, "auto-approve"],
            body: Body(enabled: enabled)
        )
        return env.conversation
    }

    public func deleteAskConversation(id: String, dryRun: Bool) async throws -> MxrAskDeleteResult {
        struct Body: Encodable { let dry_run: Bool }
        let env: MxrAskDeleteEnvelope = try await post(
            segments: ["api", "v1", "mail", "assistant", "conversations", id, "delete"],
            body: Body(dry_run: dryRun)
        )
        return env.delete
    }
}
