import Foundation

public enum SampleSettingsProvider {
    public static func accounts() -> [MxrAccountDetail] {
        [
            MxrAccountDetail(
                account_id: SampleMailboxProvider.workAccountID,
                key: "work",
                name: "Work",
                email: "bk@studio.example",
                provider_kind: "gmail",
                sync_kind: "gmail",
                send_kind: "gmail",
                is_default: true,
                capabilities: MxrAccountCapabilities(labels: true, supports_send: true, supports_server_drafts: true),
                identity: MxrAccountIdentity(color: "sky", tag: "W")
            ),
            MxrAccountDetail(
                account_id: SampleMailboxProvider.personalAccountID,
                key: "personal",
                name: "Personal",
                email: "bk@personal.example",
                provider_kind: "imap",
                sync_kind: "imap",
                send_kind: "smtp",
                capabilities: MxrAccountCapabilities(labels: false, supports_send: true),
                identity: MxrAccountIdentity(color: "amber", tag: "P")
            )
        ]
    }

    public static func addresses(accountID: String) -> [MxrAccountAddressItem] {
        if accountID == SampleMailboxProvider.workAccountID {
            return [
                MxrAccountAddressItem(email: "bk@studio.example", is_primary: true),
                MxrAccountAddressItem(email: "hello@studio.example", is_primary: false)
            ]
        }
        return [MxrAccountAddressItem(email: "bk@personal.example", is_primary: true)]
    }

    public static func labelCount(accountID: String) -> Int {
        accountID == SampleMailboxProvider.workAccountID ? 6 : 0
    }

    public static func signatures() -> [MxrSignature] {
        [
            MxrSignature(id: "sample-sig-work", name: "work", body: "BK\nStudio Example"),
            MxrSignature(id: "sample-sig-short", name: "short", body: "BK")
        ]
    }

    public static func signatureDefaults() -> [MxrSignatureDefault] {
        let all = signatures()
        return [
            MxrSignatureDefault(kind: "new", signature: all[0]),
            MxrSignatureDefault(kind: "reply", signature: all[1])
        ]
    }

    public static func snippets() -> [MxrSnippet] {
        [
            MxrSnippet(name: "thanks", body: "Thanks for the quick reply."),
            MxrSnippet(name: "later", body: "I will get back to you by Friday.")
        ]
    }

    public static func chimes() -> MxrChimeSettings {
        MxrChimeSettings(enabled: false, volume: 0.35, sent: "sent", archived: "archive", snoozed: "pop")
    }

    public static func voice(accountID: String) -> MxrVoiceProfile? {
        guard accountID == SampleMailboxProvider.workAccountID else { return nil }
        return MxrVoiceProfile(
            account_id: accountID,
            formality_score: 0.52,
            avg_sentence_len: 11.4,
            msg_count_used: 184,
            register_modes: [
                MxrVoiceRegister(register: "Colleagues", formality_score: 0.44, avg_sentence_len: 9.8),
                MxrVoiceRegister(register: "Clients", formality_score: 0.71, avg_sentence_len: 14.2)
            ],
            computed_at: Date().addingTimeInterval(-86_400 * 3)
        )
    }

    public static func llmStatus() -> MxrLlmStatus {
        MxrLlmStatus(
            enabled: true,
            provider: "openai_compatible",
            model: "qwen2.5:3b-instruct",
            api_key_env: "",
            api_key_present: false,
            features: [
                MxrLlmFeatureStatus(feature: "summarize", enabled: true, model: "qwen2.5:3b-instruct", base_url: "http://localhost:11434/v1"),
                MxrLlmFeatureStatus(feature: "draft_assist", enabled: true, model: "qwen2.5:3b-instruct", base_url: "http://localhost:11434/v1"),
                MxrLlmFeatureStatus(feature: "commitments", enabled: false, model: "qwen2.5:3b-instruct")
            ],
            keys: []
        )
    }

    public static func llmConfig() -> MxrLlmConfig {
        MxrLlmConfig(raw: [
            "enabled": .bool(true),
            "base_url": .string("http://localhost:11434/v1"),
            "model": .string("qwen2.5:3b-instruct"),
            "compose_model": .null,
            "models": .array([]),
            "api_key_env": .string(""),
            "context_window": .int(8192),
            "request_timeout_secs": .int(120),
            "allow_cloud_relationship_data": .bool(false)
        ])
    }

    public static func composeModels() -> MxrModelChoices {
        MxrModelChoices(
            current: nil,
            choices: [MxrModelChoice(id: "qwen2.5:3b-instruct", label: "Qwen 2.5 3B")]
        )
    }

    public static func marginalia() -> MxrMarginaliaStatus {
        MxrMarginaliaStatus(connected: false)
    }
}
