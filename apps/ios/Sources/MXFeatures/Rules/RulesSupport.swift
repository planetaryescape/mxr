import Foundation

enum RulePreviewPlan: Hashable, Sendable {
    case empty
    case needsSortingDetails
    case sorting(MxrRuleForm)
    case categories(MxrRuleForm, deleting: Bool)
    case dryRun(rule: String)
    case search(condition: String, accountID: String?)

    static func make(
        form: MxrRuleForm,
        saved: MxrRuleForm?,
        savedKey: String?,
        deleting: Bool
    ) -> RulePreviewPlan {
        let condition = form.condition.trimmingCharacters(in: .whitespacesAndNewlines)
        let isCategory = RuleEditorRules.isCategory(form: form, saved: saved)
        if isCategory || MxrRuleActions.hasSortingTreatment(form.action) {
            let hasName = !form.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            guard hasName, !condition.isEmpty, isCategory || form.account_id != nil else {
                return condition.isEmpty ? .empty : .needsSortingDetails
            }
            return isCategory ? .categories(form, deleting: deleting) : .sorting(form)
        }
        guard !condition.isEmpty else { return .empty }
        if let saved, let savedKey,
           condition == saved.condition.trimmingCharacters(in: .whitespacesAndNewlines),
           form.account_id == saved.account_id {
            return .dryRun(rule: savedKey)
        }
        return .search(condition: condition, accountID: form.account_id)
    }
}

enum RuleEditorRules {
    static let sortingPresets: [(action: String, title: String)] = [
        ("treatment:messages", "Sort into People"),
        ("treatment:updates", "Sort into Updates"),
        ("treatment:reading", "Sort into Reading")
    ]

    static let actionPresets: [String] = ["archive", "mark-read,archive", "label:Receipts", "move:Archive", "star", "trash", "spam"]

    static func isCategory(form: MxrRuleForm, saved: MxrRuleForm?) -> Bool {
        MxrRuleActions.hasCategoryActions(form.action) || MxrRuleActions.hasCategoryActions(saved?.action ?? "")
    }

    static func isSorting(form: MxrRuleForm, saved: MxrRuleForm?) -> Bool {
        isCategory(form: form, saved: saved) || MxrRuleActions.hasSortingTreatment(form.action)
    }

    static func fieldErrors(form: MxrRuleForm, saved: MxrRuleForm?) -> [RuleField: String] {
        var errors: [RuleField: String] = [:]
        if form.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            errors[.name] = "A rule needs a name."
        }
        if form.condition.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            errors[.condition] = "Write which mail this rule matches."
        }
        if form.action.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            errors[.action] = "Choose what the rule does."
        }
        if MxrRuleActions.hasSortingTreatment(form.action),
           !isCategory(form: form, saved: saved),
           form.account_id == nil {
            errors[.account] = "Sorting rules need one account."
        }
        return errors
    }

    static func field(forServerError message: String) -> RuleField? {
        let lower = message.lowercased()
        if lower.contains("preview") { return nil }
        if lower.contains("name is required") { return .name }
        if lower.contains("account") { return .account }
        if ["action", "treatment", "category", "label"].contains(where: lower.contains) { return .action }
        if ["condition", "query", "parse", "expected"].contains(where: lower.contains) { return .condition }
        return nil
    }

    static func summary(condition: String?, action: String?, categories: [MxrPersonalCategory] = []) -> (when: String, then: String) {
        let trimmedCondition = condition?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let when = trimmedCondition.isEmpty ? "No condition the app can show" : "When mail matches \(trimmedCondition)"
        let then = action.map { MxrRuleActions.describe($0, categories: categories) } ?? "Actions the app cannot show"
        return (when, then)
    }
}

enum RuleField: Hashable {
    case account
    case name
    case condition
    case action
}

@MainActor
struct RulesService {
    static let applyLimit = 50

    let store: AppStore

    var isSample: Bool { store.isSampleMode }

    func rules() async throws -> [MxrRuleSummary] {
        if isSample { return SampleMailboxProvider.rules() }
        return try await store.api.fetchRules()
    }

    func form(_ rule: String) async throws -> MxrRuleForm {
        if isSample {
            guard let form = SampleMailboxProvider.ruleForm(for: rule) else {
                throw MxrAPIError.serverError(status: 404, code: nil, message: "Rule not found: \(rule)")
            }
            return form
        }
        return try await store.api.fetchRuleForm(rule: rule)
    }

    func history(_ rule: String) async throws -> [MxrRuleHistoryEntry] {
        if isSample { return SampleMailboxProvider.ruleHistory(for: rule) }
        return try await store.api.fetchRuleHistory(rule: rule)
    }

    func categories() async throws -> [MxrPersonalCategory] {
        if isSample { return [] }
        return try await store.api.fetchPersonalCategories()
    }

    func preview(_ plan: RulePreviewPlan) async throws -> MxrRulePreview? {
        if isSample {
            switch plan {
            case .empty, .needsSortingDetails:
                return nil
            case .sorting(let form), .categories(let form, _):
                return MxrRulePreview(matches: SampleMailboxProvider.rulePreview(for: form), notice: "Sample mail. Nothing here is real.")
            case .dryRun(let rule):
                let form = SampleMailboxProvider.ruleForm(for: rule) ?? MxrRuleForm()
                return MxrRulePreview(matches: SampleMailboxProvider.rulePreview(for: form))
            case .search(let condition, _):
                return MxrRulePreview(matches: SampleMailboxProvider.rulePreview(for: MxrRuleForm(condition: condition)))
            }
        }
        switch plan {
        case .empty, .needsSortingDetails:
            return nil
        case .sorting(let form):
            return MxrRulePreview(treatment: try await store.api.previewRuleTreatment(form, previewToken: nil))
        case .categories(let form, let deleting):
            return MxrRulePreview(categories: try await store.api.previewRuleCategories(form, previewToken: nil, delete: deleting))
        case .dryRun(let rule):
            return MxrRulePreview(dryRun: try await store.api.dryRunRule(rule: rule))
        case .search(let condition, let accountID):
            let page = try await store.api.search(
                query: condition,
                mode: "lexical",
                scope: "messages",
                accountID: accountID,
                limit: Self.applyLimit + 1
            )
            return MxrRulePreview(search: page, limit: Self.applyLimit)
        }
    }

    func save(_ form: MxrRuleForm, existing: String?) async throws -> MxrSavedRule {
        try await store.api.upsertRuleForm(form, existingRule: existing)
    }

    func setEnabled(_ rule: MxrRuleSummary, enabled: Bool) async throws {
        guard var form = rule.form else { return }
        form.enabled = enabled
        _ = try await store.api.upsertRuleForm(form, existingRule: rule.id)
    }

    func delete(_ rule: String) async throws {
        try await store.api.deleteRule(rule: rule)
    }

    func applySorting(_ plan: RulePreviewPlan, token: String) async throws -> MxrRulePreview {
        switch plan {
        case .sorting(let form):
            return MxrRulePreview(treatment: try await store.api.previewRuleTreatment(form, previewToken: token))
        case .categories(let form, let deleting):
            return MxrRulePreview(categories: try await store.api.previewRuleCategories(form, previewToken: token, delete: deleting))
        default:
            throw MxrAPIError.serverError(status: 400, code: nil, message: "Preview this sorting rule first.")
        }
    }

    func applyMailActions(_ actions: [MxrRuleMailAction], messageIDs: [String]) async throws -> MxrRuleApplyResult {
        try await store.api.runRuleMailActions(actions, messageIDs: messageIDs)
    }

    func showSampleNotice() {
        store.showToast(UndoToastState(message: "Sample rules are not saved.", glyphName: MXGlyph.warning.systemName, canUndo: false))
    }

    static func message(for error: Error) -> String {
        (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
    }
}
