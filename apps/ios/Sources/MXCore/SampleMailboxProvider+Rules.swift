import Foundation

public extension SampleMailboxProvider {
    static func rules() -> [MxrRuleSummary] {
        [
            MxrRuleSummary(
                id: "sample-rule-receipts",
                account_id: personalAccountID,
                name: "Label receipts",
                priority: 10,
                condition: "from:orders@kestrelbooks.example",
                action: "label:Receipts",
                last_fired_at: ISO8601DateFormatter().string(from: Date().addingTimeInterval(-3_600)),
                fire_count: 14
            ),
            MxrRuleSummary(
                id: "sample-rule-github",
                account_id: workAccountID,
                name: "Quiet GitHub notifications",
                priority: 50,
                condition: "from:notifications@github.com",
                action: "mark-read,archive",
                last_fired_at: ISO8601DateFormatter().string(from: Date().addingTimeInterval(-86_400)),
                fire_count: 236
            ),
            MxrRuleSummary(
                id: "sample-rule-changelog",
                account_id: workAccountID,
                name: "Newsletters to Reading",
                enabled: false,
                priority: 100,
                condition: "from:editors@changelog.example",
                action: "treatment:reading"
            )
        ]
    }

    static func ruleForm(for rule: String) -> MxrRuleForm? {
        rules().first { $0.id == rule || $0.name == rule }?.form
    }

    static func ruleHistory(for rule: String) -> [MxrRuleHistoryEntry] {
        guard let match = rules().first(where: { $0.id == rule || $0.name == rule }) else { return [] }
        let now = Date()
        let stamp: (TimeInterval) -> String = { ISO8601DateFormatter().string(from: now.addingTimeInterval($0)) }
        return [
            MxrRuleHistoryEntry(
                rule_id: match.id,
                rule_name: match.name,
                message_id: "sample-message-rule-1",
                actions_applied: MxrRuleActions.trimmedParts(match.action ?? ""),
                timestamp: stamp(-3_600),
                success: true
            ),
            MxrRuleHistoryEntry(
                rule_id: match.id,
                rule_name: match.name,
                message_id: "sample-message-rule-2",
                actions_applied: MxrRuleActions.trimmedParts(match.action ?? ""),
                timestamp: stamp(-86_400),
                success: true
            )
        ]
    }

    static func rulePreview(for form: MxrRuleForm) -> [MxrRulePreviewMatch] {
        let condition = form.condition.lowercased()
        return [
            MxrRulePreviewMatch(messageID: "sample-message-rule-1", from: "orders@kestrelbooks.example", subject: "Your order has shipped"),
            MxrRulePreviewMatch(messageID: "sample-message-rule-2", from: "notifications@github.com", subject: "[mxr] New pull request"),
            MxrRulePreviewMatch(messageID: "sample-message-rule-3", from: "editors@changelog.example", subject: "The state of Rust in 2026")
        ].filter { condition.isEmpty || condition.contains($0.from) || !condition.contains("from:") }
    }
}
