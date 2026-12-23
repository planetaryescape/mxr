import Foundation

public struct MxrSignature: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let name: String
    public let body: String

    public init(id: String, name: String, body: String) {
        self.id = id
        self.name = name
        self.body = body
    }
}

public struct MxrSignatureDefault: Codable, Sendable, Equatable {
    public let kind: String
    public let account_id: String?
    public let from_email: String?
    public let signature: MxrSignature

    public init(kind: String, account_id: String? = nil, from_email: String? = nil, signature: MxrSignature) {
        self.kind = kind
        self.account_id = account_id
        self.from_email = from_email
        self.signature = signature
    }

    public var isGeneral: Bool { account_id == nil && from_email == nil }
}

public struct MxrSignaturesEnvelope: Codable, Sendable {
    public let signatures: [MxrSignature]
}

public struct MxrSignatureDefaultsEnvelope: Codable, Sendable {
    public let defaults: [MxrSignatureDefault]
}

public enum MxrSignatureKind: String, CaseIterable, Sendable {
    case new
    case reply

    public var title: String {
        switch self {
        case .new: "New mail"
        case .reply: "Replies"
        }
    }
}

public struct MxrSnippet: Codable, Sendable, Equatable, Identifiable {
    public let name: String
    public let body: String
    public let vars: [String]

    public var id: String { name }

    enum CodingKeys: String, CodingKey { case name, body, vars }

    public init(name: String, body: String, vars: [String] = []) {
        self.name = name
        self.body = body
        self.vars = vars
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        body = try c.decodeIfPresent(String.self, forKey: .body) ?? ""
        vars = try c.decodeIfPresent([String].self, forKey: .vars) ?? []
    }
}

public struct MxrSnippetsEnvelope: Codable, Sendable {
    public let snippets: [MxrSnippet]
}

public enum MxrChimeEvent: String, CaseIterable, Sendable, Identifiable {
    case sent
    case archived
    case snoozed

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .sent: "Send"
        case .archived: "Archive"
        case .snoozed: "Snooze"
        }
    }

    public var detail: String {
        switch self {
        case .sent: "When a message goes out."
        case .archived: "Archive and sweep, once per action."
        case .snoozed: "When a conversation is put off."
        }
    }
}

public struct MxrChimeSettings: Codable, Sendable, Equatable {
    public var enabled: Bool
    public var volume: Double
    public var sent: String
    public var archived: String
    public var snoozed: String

    public static let sounds: [(value: String, title: String)] = [
        ("sent", "Sent"),
        ("archive", "Archive"),
        ("pop", "Pop"),
        ("glass", "Glass"),
        ("bell", "Bell"),
        ("thud", "Thud"),
        ("alert", "Alert"),
        ("none", "None")
    ]

    public init(enabled: Bool, volume: Double, sent: String, archived: String, snoozed: String) {
        self.enabled = enabled
        self.volume = volume
        self.sent = sent
        self.archived = archived
        self.snoozed = snoozed
    }

    public func sound(for event: MxrChimeEvent) -> String {
        switch event {
        case .sent: sent
        case .archived: archived
        case .snoozed: snoozed
        }
    }

    public mutating func setSound(_ sound: String, for event: MxrChimeEvent) {
        switch event {
        case .sent: sent = sound
        case .archived: archived = sound
        case .snoozed: snoozed = sound
        }
    }
}

public struct MxrChimePatch: Encodable, Sendable, Equatable {
    public var enabled: Bool?
    public var volume: Double?
    public var sent: String?
    public var archived: String?
    public var snoozed: String?

    public init(enabled: Bool? = nil, volume: Double? = nil, sent: String? = nil, archived: String? = nil, snoozed: String? = nil) {
        self.enabled = enabled
        self.volume = volume
        self.sent = sent
        self.archived = archived
        self.snoozed = snoozed
    }

    public static func sound(_ sound: String, for event: MxrChimeEvent) -> MxrChimePatch {
        switch event {
        case .sent: MxrChimePatch(sent: sound)
        case .archived: MxrChimePatch(archived: sound)
        case .snoozed: MxrChimePatch(snoozed: sound)
        }
    }
}

public struct MxrChimesEnvelope: Codable, Sendable {
    public let config: MxrChimeSettings
}

public struct MxrVoiceRegister: Codable, Sendable, Equatable {
    public let register: String
    public let formality_score: Double
    public let avg_sentence_len: Double
}

public struct MxrVoiceProfile: Codable, Sendable, Equatable {
    public let account_id: String
    public let formality_score: Double
    public let avg_sentence_len: Double
    public let msg_count_used: Int
    public let register_modes: [MxrVoiceRegister]
    public let computed_at: Date?

    enum CodingKeys: String, CodingKey {
        case account_id, formality_score, avg_sentence_len, msg_count_used, register_modes, computed_at
    }

    public init(account_id: String, formality_score: Double, avg_sentence_len: Double, msg_count_used: Int, register_modes: [MxrVoiceRegister] = [], computed_at: Date? = nil) {
        self.account_id = account_id
        self.formality_score = formality_score
        self.avg_sentence_len = avg_sentence_len
        self.msg_count_used = msg_count_used
        self.register_modes = register_modes
        self.computed_at = computed_at
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decode(String.self, forKey: .account_id)
        formality_score = try c.decodeIfPresent(Double.self, forKey: .formality_score) ?? 0
        avg_sentence_len = try c.decodeIfPresent(Double.self, forKey: .avg_sentence_len) ?? 0
        msg_count_used = try c.decodeIfPresent(Int.self, forKey: .msg_count_used) ?? 0
        register_modes = try c.decodeIfPresent([MxrVoiceRegister].self, forKey: .register_modes) ?? []
        computed_at = MxrLenientDate.parse(try c.decodeIfPresent(String.self, forKey: .computed_at))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(account_id, forKey: .account_id)
        try c.encode(formality_score, forKey: .formality_score)
        try c.encode(avg_sentence_len, forKey: .avg_sentence_len)
        try c.encode(msg_count_used, forKey: .msg_count_used)
        try c.encode(register_modes, forKey: .register_modes)
        try c.encodeIfPresent(computed_at.map { ISO8601DateFormatter().string(from: $0) }, forKey: .computed_at)
    }

    public static func formality(_ score: Double) -> String {
        let tone = score >= 0.68 ? "Formal" : score <= 0.38 ? "Casual" : "Neutral"
        return "\(tone) (\(String(format: "%.2f", score)))"
    }
}

public struct MxrVoiceEnvelope: Codable, Sendable {
    public let profile: MxrVoiceProfile?
}

public struct MxrLlmRouteStatus: Codable, Sendable, Equatable {
    public let provider: String?
    public let base_url: String?
    public let model: String
    public let state: String
    public let retry_at: Date?
    public let reason: String?
    public let next: Bool

    enum CodingKeys: String, CodingKey { case provider, base_url, model, state, retry_at, reason, next }

    public init(provider: String? = nil, base_url: String? = nil, model: String, state: String, retry_at: Date? = nil, reason: String? = nil, next: Bool = false) {
        self.provider = provider
        self.base_url = base_url
        self.model = model
        self.state = state
        self.retry_at = retry_at
        self.reason = reason
        self.next = next
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        provider = try c.decodeIfPresent(String.self, forKey: .provider)
        base_url = try c.decodeIfPresent(String.self, forKey: .base_url)
        model = try c.decodeIfPresent(String.self, forKey: .model) ?? ""
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "ok"
        retry_at = MxrLenientDate.parse(try c.decodeIfPresent(String.self, forKey: .retry_at))
        reason = try c.decodeIfPresent(String.self, forKey: .reason)
        next = try c.decodeIfPresent(Bool.self, forKey: .next) ?? false
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(provider, forKey: .provider)
        try c.encodeIfPresent(base_url, forKey: .base_url)
        try c.encode(model, forKey: .model)
        try c.encode(state, forKey: .state)
        try c.encodeIfPresent(reason, forKey: .reason)
        try c.encode(next, forKey: .next)
    }

    public var stateLabel: String {
        let suffix = reason.map { " (\($0))" } ?? ""
        switch state {
        case "ok": return "OK"
        case "no_key": return "No key"
        case "cooling":
            let at = retry_at.map { $0.formatted(date: .omitted, time: .shortened) } ?? "soon"
            return "Cooling until \(at)\(suffix)"
        case "broken": return "Broken: \(reason ?? "needs attention")"
        case "recovering": return "Retry due\(suffix)"
        case "probing": return "Being retried\(suffix)"
        default: return state
        }
    }

    public var isHealthy: Bool { state == "ok" }
    public var isBroken: Bool { state == "broken" }
}

public struct MxrLlmFeatureStatus: Codable, Sendable, Equatable, Identifiable {
    public let feature: String
    public let enabled: Bool
    public let model: String
    public let routed: Bool
    public let cloud: Bool
    public let base_url: String?
    public let routes: [MxrLlmRouteStatus]
    public let blocked: String?
    public let endpoint: MxrLlmRouteStatus?
    public let fallback: [MxrLlmRouteStatus]
    public let fallback_endpoints: [MxrLlmRouteStatus]
    public let fallback_withheld: String?

    public var id: String { feature }

    enum CodingKeys: String, CodingKey {
        case feature, enabled, model, routed, cloud, base_url, routes, blocked, endpoint, fallback, fallback_endpoints, fallback_withheld
    }

    public init(feature: String, enabled: Bool, model: String, routed: Bool = false, cloud: Bool = false, base_url: String? = nil, routes: [MxrLlmRouteStatus] = [], blocked: String? = nil, endpoint: MxrLlmRouteStatus? = nil, fallback: [MxrLlmRouteStatus] = [], fallback_endpoints: [MxrLlmRouteStatus] = [], fallback_withheld: String? = nil) {
        self.feature = feature
        self.enabled = enabled
        self.model = model
        self.routed = routed
        self.cloud = cloud
        self.base_url = base_url
        self.routes = routes
        self.blocked = blocked
        self.endpoint = endpoint
        self.fallback = fallback
        self.fallback_endpoints = fallback_endpoints
        self.fallback_withheld = fallback_withheld
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        feature = try c.decode(String.self, forKey: .feature)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
        model = try c.decodeIfPresent(String.self, forKey: .model) ?? ""
        routed = try c.decodeIfPresent(Bool.self, forKey: .routed) ?? false
        cloud = try c.decodeIfPresent(Bool.self, forKey: .cloud) ?? false
        base_url = try c.decodeIfPresent(String.self, forKey: .base_url)
        routes = try c.decodeIfPresent([MxrLlmRouteStatus].self, forKey: .routes) ?? []
        blocked = try c.decodeIfPresent(String.self, forKey: .blocked)
        endpoint = try c.decodeIfPresent(MxrLlmRouteStatus.self, forKey: .endpoint)
        fallback = try c.decodeIfPresent([MxrLlmRouteStatus].self, forKey: .fallback) ?? []
        fallback_endpoints = try c.decodeIfPresent([MxrLlmRouteStatus].self, forKey: .fallback_endpoints) ?? []
        fallback_withheld = try c.decodeIfPresent(String.self, forKey: .fallback_withheld)
    }

    public var title: String {
        let words = feature.replacingOccurrences(of: "_", with: " ")
        return words.prefix(1).uppercased() + words.dropFirst()
    }

    public var chain: [MxrLlmRouteStatus] {
        if let endpoint { return [endpoint] + fallback + fallback_endpoints }
        if routed { return routes + fallback_endpoints }
        return []
    }
}

public struct MxrLlmKeyStatus: Codable, Sendable, Equatable, Identifiable {
    public let provider: String
    public let present: Bool
    public let source: String?
    public let env_var: String

    public var id: String { provider }

    enum CodingKeys: String, CodingKey { case provider, present, source, env_var }

    public init(provider: String, present: Bool, source: String? = nil, env_var: String) {
        self.provider = provider
        self.present = present
        self.source = source
        self.env_var = env_var
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        provider = try c.decode(String.self, forKey: .provider)
        present = try c.decodeIfPresent(Bool.self, forKey: .present) ?? false
        source = try c.decodeIfPresent(String.self, forKey: .source)
        env_var = try c.decodeIfPresent(String.self, forKey: .env_var) ?? ""
    }

    public var line: String {
        guard present else { return "No key. Set \(env_var) or store one." }
        return source == "stored" ? "Key stored" : "Key from \(env_var)"
    }
}

public enum MxrLlmProviderName {
    public static func title(_ provider: String) -> String {
        switch provider {
        case "openrouter": "OpenRouter"
        case "openai": "OpenAI"
        case "anthropic": "Anthropic"
        default: provider
        }
    }
}

public struct MxrLlmStatus: Codable, Sendable, Equatable {
    public let enabled: Bool
    public let provider: String
    public let model: String
    public let api_key_env: String?
    public let api_key_present: Bool
    public let features: [MxrLlmFeatureStatus]
    public let keys: [MxrLlmKeyStatus]

    enum CodingKeys: String, CodingKey { case enabled, provider, model, api_key_env, api_key_present, features, keys }

    public init(enabled: Bool, provider: String, model: String, api_key_env: String? = nil, api_key_present: Bool = false, features: [MxrLlmFeatureStatus] = [], keys: [MxrLlmKeyStatus] = []) {
        self.enabled = enabled
        self.provider = provider
        self.model = model
        self.api_key_env = api_key_env
        self.api_key_present = api_key_present
        self.features = features
        self.keys = keys
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
        provider = try c.decodeIfPresent(String.self, forKey: .provider) ?? ""
        model = try c.decodeIfPresent(String.self, forKey: .model) ?? ""
        api_key_env = try c.decodeIfPresent(String.self, forKey: .api_key_env)
        api_key_present = try c.decodeIfPresent(Bool.self, forKey: .api_key_present) ?? false
        features = try c.decodeIfPresent([MxrLlmFeatureStatus].self, forKey: .features) ?? []
        keys = try c.decodeIfPresent([MxrLlmKeyStatus].self, forKey: .keys) ?? []
    }

    public var keyLine: String {
        if provider == "routed" {
            return api_key_present ? "Claude keys: at least one present." : "Claude keys: none present."
        }
        if let env = api_key_env, !env.isEmpty {
            return "API key variable \(env): \(api_key_present ? "present" : "missing")."
        }
        return "No API key variable set."
    }
}

public struct MxrLlmStatusEnvelope: Codable, Sendable {
    public let status: MxrLlmStatus
}

public struct MxrLlmOverrideFeature: Sendable, Identifiable {
    public let key: String
    public let title: String
    public var id: String { key }

    public static let editable: [MxrLlmOverrideFeature] = [
        MxrLlmOverrideFeature(key: "summarize", title: "Summaries"),
        MxrLlmOverrideFeature(key: "relationship_summary", title: "Relationship summaries"),
        MxrLlmOverrideFeature(key: "commitments", title: "Commitments")
    ]
}

public struct MxrLlmConfig: Codable, Sendable, Equatable {
    public var raw: [String: MxrJSONValue]

    public init(raw: [String: MxrJSONValue]) {
        self.raw = raw
    }

    public init(from decoder: Decoder) throws {
        raw = try decoder.singleValueContainer().decode([String: MxrJSONValue].self)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(raw)
    }

    public var enabled: Bool {
        get { raw["enabled"]?.boolValue ?? false }
        set { raw["enabled"] = .bool(newValue) }
    }

    public var allowCloudRelationshipData: Bool {
        get { raw["allow_cloud_relationship_data"]?.boolValue ?? false }
        set { raw["allow_cloud_relationship_data"] = .bool(newValue) }
    }

    public var baseURL: String {
        get { raw["base_url"]?.stringValue ?? "" }
        set { raw["base_url"] = .string(newValue) }
    }

    public var model: String {
        get { raw["model"]?.stringValue ?? "" }
        set { raw["model"] = .string(newValue) }
    }

    public var composeModel: String {
        get { raw["compose_model"]?.stringValue ?? "" }
        set {
            let trimmed = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
            raw["compose_model"] = trimmed.isEmpty ? .null : .string(trimmed)
        }
    }

    public var apiKeyEnv: String {
        get { raw["api_key_env"]?.stringValue ?? "" }
        set { raw["api_key_env"] = .string(newValue) }
    }

    public var contextWindow: Int64 {
        get { raw["context_window"]?.intValue ?? 0 }
        set { raw["context_window"] = .int(newValue) }
    }

    public var requestTimeoutSecs: Int64 {
        get { raw["request_timeout_secs"]?.intValue ?? 0 }
        set { raw["request_timeout_secs"] = .int(newValue) }
    }

    public var problem: String? {
        if baseURL.trimmingCharacters(in: .whitespaces).isEmpty { return "Enter a base URL." }
        if model.trimmingCharacters(in: .whitespaces).isEmpty { return "Enter a model." }
        if contextWindow <= 0 { return "The context window must be more than 0." }
        if requestTimeoutSecs <= 0 { return "The request timeout must be more than 0 seconds." }
        return nil
    }

    private func overrideObject(_ feature: String) -> [String: MxrJSONValue] {
        if case .object(let o)? = raw["overrides"]?[feature] { return o }
        return [:]
    }

    public func overrideEnabled(_ feature: String) -> Bool? {
        overrideObject(feature)["enabled"]?.boolValue
    }

    public func overrideString(_ feature: String, _ field: String) -> String {
        overrideObject(feature)[field]?.stringValue ?? ""
    }

    public mutating func setOverride(_ feature: String, field: String, value: MxrJSONValue) {
        var overrides: [String: MxrJSONValue] = [:]
        if case .object(let existing)? = raw["overrides"] { overrides = existing }
        var item = overrideObject(feature)
        let cleaned: MxrJSONValue
        if case .string(let text) = value {
            let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
            cleaned = trimmed.isEmpty ? .null : .string(trimmed)
        } else {
            cleaned = value
        }
        item[field] = cleaned
        for name in ["enabled", "base_url", "model", "api_key_env", "context_window", "request_timeout_secs"] where item[name] == nil {
            item[name] = .null
        }
        let hasValue = item.values.contains { !$0.isNull }
        overrides[feature] = hasValue ? .object(item) : .null
        raw["overrides"] = .object(overrides)
    }
}

public struct MxrLlmConfigEnvelope: Codable, Sendable {
    public let config: MxrLlmConfig
}

public struct MxrModelChoice: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let label: String
    public let cloud: Bool
    public let available: Bool
    public let unavailable_reason: String?

    enum CodingKeys: String, CodingKey { case id, label, cloud, available, unavailable_reason }

    public init(id: String, label: String, cloud: Bool = false, available: Bool = true, unavailable_reason: String? = nil) {
        self.id = id
        self.label = label
        self.cloud = cloud
        self.available = available
        self.unavailable_reason = unavailable_reason
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? id
        cloud = try c.decodeIfPresent(Bool.self, forKey: .cloud) ?? false
        available = try c.decodeIfPresent(Bool.self, forKey: .available) ?? false
        unavailable_reason = try c.decodeIfPresent(String.self, forKey: .unavailable_reason)
    }
}

public struct MxrModelChoices: Codable, Sendable, Equatable {
    public let current: String?
    public let choices: [MxrModelChoice]
}

public struct MxrModelChoicesEnvelope: Codable, Sendable {
    public let models: MxrModelChoices
}

public struct MxrMarginaliaStatus: Codable, Sendable, Equatable {
    public let connected: Bool
    public let url: String?
    public let host: String?
    public let sent: Int

    public init(connected: Bool, url: String? = nil, host: String? = nil, sent: Int = 0) {
        self.connected = connected
        self.url = url
        self.host = host
        self.sent = sent
    }
}

public struct MxrMarginaliaStatusEnvelope: Codable, Sendable {
    public let status: MxrMarginaliaStatus
}

public struct MxrMarginaliaFailure: Codable, Sendable, Equatable {
    public let item_key: String
    public let error: String
}

public struct MxrMarginaliaSync: Codable, Sendable, Equatable {
    public let items: Int
    public let added: Int
    public let removed: Int
    public let forgotten: Int
    public let failed: [MxrMarginaliaFailure]

    enum CodingKeys: String, CodingKey { case items, added, removed, forgotten, failed }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        items = try c.decodeIfPresent(Int.self, forKey: .items) ?? 0
        added = try c.decodeIfPresent(Int.self, forKey: .added) ?? 0
        removed = try c.decodeIfPresent(Int.self, forKey: .removed) ?? 0
        forgotten = try c.decodeIfPresent(Int.self, forKey: .forgotten) ?? 0
        failed = try c.decodeIfPresent([MxrMarginaliaFailure].self, forKey: .failed) ?? []
    }

    public var summary: String {
        "Read highlights on \(items) item\(items == 1 ? "" : "s"): \(added) new, \(removed) removed."
    }
}

public struct MxrMarginaliaSyncEnvelope: Codable, Sendable {
    public let sync: MxrMarginaliaSync
}

public struct MxrMarginaliaSend: Codable, Sendable, Equatable {
    public let item_key: String
    public let dry_run: Bool
    public let host: String
    public let title: String
    public let view: String
    public let bytes: UInt64
    public let fetch_first: String?
    public let already_sent: Bool
    public let marginalia: MxrReadingMarginalia?
    public let copy: String

    enum CodingKeys: String, CodingKey {
        case item_key, dry_run, host, title, view, bytes, fetch_first, already_sent, marginalia, copy
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        item_key = try c.decodeIfPresent(String.self, forKey: .item_key) ?? ""
        dry_run = try c.decodeIfPresent(Bool.self, forKey: .dry_run) ?? false
        host = try c.decodeIfPresent(String.self, forKey: .host) ?? ""
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        view = try c.decodeIfPresent(String.self, forKey: .view) ?? "issue"
        bytes = try c.decodeIfPresent(UInt64.self, forKey: .bytes) ?? 0
        fetch_first = try c.decodeIfPresent(String.self, forKey: .fetch_first)
        already_sent = try c.decodeIfPresent(Bool.self, forKey: .already_sent) ?? false
        marginalia = try c.decodeIfPresent(MxrReadingMarginalia.self, forKey: .marginalia)
        copy = try c.decodeIfPresent(String.self, forKey: .copy) ?? "Sent to Marginalia."
    }
}

public struct MxrMarginaliaSendEnvelope: Codable, Sendable {
    public let send: MxrMarginaliaSend
}
