import Foundation

public extension MxrAPIClient {
    func fetchRules() async throws -> [MxrRuleSummary] {
        let env: MxrRulesEnvelope = try await get("/api/v1/platform/rules")
        return env.rules
    }

    func fetchRuleForm(rule: String) async throws -> MxrRuleForm {
        let env: MxrRuleFormEnvelope = try await get(
            "/api/v1/platform/rules/form",
            query: [URLQueryItem(name: "rule", value: rule)]
        )
        return env.form
    }

    func fetchRuleHistory(rule: String) async throws -> [MxrRuleHistoryEntry] {
        let env: MxrRuleHistoryEnvelope = try await get(
            "/api/v1/platform/rules/history",
            query: [URLQueryItem(name: "rule", value: rule)]
        )
        return env.entries
    }

    func dryRunRule(rule: String) async throws -> MxrRuleDryRunEnvelope {
        try await get(
            "/api/v1/platform/rules/dry-run",
            query: [URLQueryItem(name: "rule", value: rule)]
        )
    }

    func upsertRuleForm(_ form: MxrRuleForm, existingRule: String?) async throws -> MxrSavedRule {
        struct Body: Encodable {
            let existing_rule: String?
            let account_id: String?
            let name: String
            let condition: String
            let action: String
            let priority: Int
            let enabled: Bool

            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(existing_rule, forKey: .existing_rule)
                try c.encode(account_id, forKey: .account_id)
                try c.encode(name, forKey: .name)
                try c.encode(condition, forKey: .condition)
                try c.encode(action, forKey: .action)
                try c.encode(priority, forKey: .priority)
                try c.encode(enabled, forKey: .enabled)
            }

            enum CodingKeys: String, CodingKey {
                case existing_rule, account_id, name, condition, action, priority, enabled
            }
        }
        let env: MxrSavedRuleEnvelope = try await post(
            "/api/v1/platform/rules/upsert-form",
            body: Body(
                existing_rule: existingRule,
                account_id: form.account_id,
                name: form.name,
                condition: form.condition,
                action: form.action,
                priority: form.priority,
                enabled: form.enabled
            )
        )
        return env.rule
    }

    func deleteRule(rule: String) async throws {
        struct Body: Encodable { let rule: String }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post("/api/v1/platform/rules/delete", body: Body(rule: rule))
    }

    func previewRuleTreatment(_ form: MxrRuleForm, previewToken: String?) async throws -> MxrRuleTreatmentPreview {
        struct Body: Encodable {
            let form: MxrRuleForm
            let preview_token: String?

            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(form, forKey: .form)
                try c.encode(preview_token, forKey: .preview_token)
            }

            enum CodingKeys: String, CodingKey { case form, preview_token }
        }
        return try await post(
            "/api/v1/platform/rules/treatment",
            body: Body(form: form, preview_token: previewToken)
        )
    }

    func previewRuleCategories(
        _ form: MxrRuleForm,
        previewToken: String?,
        delete: Bool
    ) async throws -> MxrRuleCategoriesPreview {
        struct Body: Encodable {
            let form: MxrRuleForm
            let preview_token: String?
            let delete: Bool

            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(form, forKey: .form)
                try c.encode(preview_token, forKey: .preview_token)
                try c.encode(delete, forKey: .delete)
            }

            enum CodingKeys: String, CodingKey { case form, preview_token, delete }
        }
        return try await post(
            "/api/v1/platform/rules/categories",
            body: Body(form: form, preview_token: previewToken, delete: delete)
        )
    }

    func fetchPersonalCategories(accountID: String? = nil) async throws -> [MxrPersonalCategory] {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account_id", value: accountID)) }
        let env: MxrPersonalCategoriesEnvelope = try await get("/api/v1/mail/categories", query: query)
        return env.categories
    }

    func mutateSpam(messageIDs: [String]) async throws -> MxrMutationEnvelope {
        struct Body: Encodable { let message_ids: [String] }
        return try await post("/api/v1/mail/mutations/spam", body: Body(message_ids: messageIDs))
    }

    func mutateReadAndArchive(messageIDs: [String]) async throws -> MxrMutationEnvelope {
        struct Body: Encodable { let message_ids: [String] }
        return try await post("/api/v1/mail/mutations/read-and-archive", body: Body(message_ids: messageIDs))
    }

    func mutateMove(messageIDs: [String], targetLabel: String) async throws -> MxrMutationEnvelope {
        struct Body: Encodable { let message_ids: [String]; let target_label: String }
        return try await post(
            "/api/v1/mail/mutations/move",
            body: Body(message_ids: messageIDs, target_label: targetLabel)
        )
    }

    func runRuleMailActions(_ actions: [MxrRuleMailAction], messageIDs: [String]) async throws -> MxrMutationEnvelope {
        if actions == [.read, .archive] {
            return try await mutateReadAndArchive(messageIDs: messageIDs)
        }
        var last: MxrMutationEnvelope?
        for action in actions {
            last = try await runRuleMailAction(action, messageIDs: messageIDs)
        }
        guard let last else {
            throw MxrAPIError.serverError(status: 400, code: nil, message: "No actions to apply.")
        }
        return last
    }

    private func runRuleMailAction(_ action: MxrRuleMailAction, messageIDs: [String]) async throws -> MxrMutationEnvelope {
        switch action {
        case .archive: return try await mutateArchive(messageIDs: messageIDs)
        case .trash: return try await mutateTrash(messageIDs: messageIDs)
        case .spam: return try await mutateSpam(messageIDs: messageIDs)
        case .star: return try await mutateStar(messageIDs: messageIDs, starred: true)
        case .read: return try await mutateRead(messageIDs: messageIDs, read: true)
        case .unread: return try await mutateRead(messageIDs: messageIDs, read: false)
        case .readAndArchive: return try await mutateReadAndArchive(messageIDs: messageIDs)
        case .labelAdd(let label): return try await modifyLabels(messageIDs: messageIDs, add: [label])
        case .labelRemove(let label): return try await modifyLabels(messageIDs: messageIDs, remove: [label])
        case .move(let label): return try await mutateMove(messageIDs: messageIDs, targetLabel: label)
        }
    }
}
