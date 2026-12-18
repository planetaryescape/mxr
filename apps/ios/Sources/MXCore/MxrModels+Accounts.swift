import Foundation

public enum MxrJSONValue: Codable, Sendable, Equatable {
    case null
    case bool(Bool)
    case int(Int64)
    case double(Double)
    case string(String)
    case array([MxrJSONValue])
    case object([String: MxrJSONValue])

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() {
            self = .null
        } else if let value = try? c.decode(Bool.self) {
            self = .bool(value)
        } else if let value = try? c.decode(Int64.self) {
            self = .int(value)
        } else if let value = try? c.decode(Double.self) {
            self = .double(value)
        } else if let value = try? c.decode(String.self) {
            self = .string(value)
        } else if let value = try? c.decode([MxrJSONValue].self) {
            self = .array(value)
        } else {
            self = .object(try c.decode([String: MxrJSONValue].self))
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let value): try c.encode(value)
        case .int(let value): try c.encode(value)
        case .double(let value): try c.encode(value)
        case .string(let value): try c.encode(value)
        case .array(let value): try c.encode(value)
        case .object(let value): try c.encode(value)
        }
    }

    public subscript(key: String) -> MxrJSONValue? {
        if case .object(let object) = self { return object[key] }
        return nil
    }

    public var stringValue: String? {
        if case .string(let value) = self { return value }
        return nil
    }

    public var boolValue: Bool? {
        if case .bool(let value) = self { return value }
        return nil
    }

    public var intValue: Int64? {
        switch self {
        case .int(let value): return value
        case .double(let value) where value.rounded() == value: return Int64(value)
        default: return nil
        }
    }

    public var isNull: Bool {
        if case .null = self { return true }
        return false
    }
}

enum MxrLenientDate {
    static func parse(_ raw: String?) -> Date? {
        guard let raw, !raw.isEmpty else { return nil }
        if let date = MxrJSON.parseDate(raw) { return date }
        guard let dot = raw.firstIndex(of: "."),
              let zone = raw[dot...].firstIndex(where: { $0 == "Z" || $0 == "+" || $0 == "-" }) else { return nil }
        let fraction = raw[raw.index(after: dot)..<zone].prefix(3)
        return MxrJSON.parseDate(String(raw[..<dot]) + "." + fraction + String(raw[zone...]))
    }
}

public struct MxrAccountCapabilities: Codable, Sendable, Equatable {
    public let labels: Bool
    public let supports_send: Bool
    public let supports_server_drafts: Bool

    enum CodingKeys: String, CodingKey { case labels, supports_send, supports_server_drafts }

    public init(labels: Bool = false, supports_send: Bool = false, supports_server_drafts: Bool = false) {
        self.labels = labels
        self.supports_send = supports_send
        self.supports_server_drafts = supports_server_drafts
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        labels = try c.decodeIfPresent(Bool.self, forKey: .labels) ?? false
        supports_send = try c.decodeIfPresent(Bool.self, forKey: .supports_send) ?? false
        supports_server_drafts = try c.decodeIfPresent(Bool.self, forKey: .supports_server_drafts) ?? false
    }
}

public enum MxrOAuthProvider: String, Sendable {
    case google = "Google"
    case microsoft = "Microsoft"
}

public struct MxrAccountDetail: Codable, Sendable, Identifiable, Equatable {
    public let account_id: String
    public let key: String?
    public let name: String
    public let email: String
    public let provider_kind: String
    public let sync_kind: String?
    public let send_kind: String?
    public let enabled: Bool
    public let is_default: Bool
    public let editable: String?
    public let sync: MxrJSONValue?
    public let send: MxrJSONValue?
    public let capabilities: MxrAccountCapabilities
    public let identity: MxrAccountIdentity?

    public var id: String { account_id }

    enum CodingKeys: String, CodingKey {
        case account_id, key, name, email, provider_kind, sync_kind, send_kind
        case enabled, is_default, editable, sync, send, capabilities, identity
    }

    public init(
        account_id: String,
        key: String?,
        name: String,
        email: String,
        provider_kind: String,
        sync_kind: String? = nil,
        send_kind: String? = nil,
        enabled: Bool = true,
        is_default: Bool = false,
        editable: String? = "full",
        sync: MxrJSONValue? = nil,
        send: MxrJSONValue? = nil,
        capabilities: MxrAccountCapabilities = MxrAccountCapabilities(),
        identity: MxrAccountIdentity? = nil
    ) {
        self.account_id = account_id
        self.key = key
        self.name = name
        self.email = email
        self.provider_kind = provider_kind
        self.sync_kind = sync_kind
        self.send_kind = send_kind
        self.enabled = enabled
        self.is_default = is_default
        self.editable = editable
        self.sync = sync
        self.send = send
        self.capabilities = capabilities
        self.identity = identity
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        account_id = try c.decode(String.self, forKey: .account_id)
        key = try c.decodeIfPresent(String.self, forKey: .key)
        email = try c.decodeIfPresent(String.self, forKey: .email) ?? ""
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? email
        provider_kind = try c.decodeIfPresent(String.self, forKey: .provider_kind) ?? "unknown"
        sync_kind = try c.decodeIfPresent(String.self, forKey: .sync_kind)
        send_kind = try c.decodeIfPresent(String.self, forKey: .send_kind)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
        is_default = try c.decodeIfPresent(Bool.self, forKey: .is_default) ?? false
        editable = try c.decodeIfPresent(String.self, forKey: .editable)
        sync = try c.decodeIfPresent(MxrJSONValue.self, forKey: .sync)
        send = try c.decodeIfPresent(MxrJSONValue.self, forKey: .send)
        capabilities = try c.decodeIfPresent(MxrAccountCapabilities.self, forKey: .capabilities) ?? MxrAccountCapabilities()
        identity = try c.decodeIfPresent(MxrAccountIdentity.self, forKey: .identity)
    }

    public var displayName: String { name.isEmpty ? email : name }

    public var configKey: String { key ?? account_id }

    public var isFullyEditable: Bool { key != nil && (editable ?? "full") == "full" }

    public var syncKind: String { sync_kind ?? provider_kind }

    public var oauthProvider: MxrOAuthProvider? {
        let kind = syncKind.lowercased()
        if kind.contains("gmail") { return .google }
        if kind.contains("outlook") { return .microsoft }
        return nil
    }

    public var usesPassword: Bool {
        let kind = syncKind.lowercased()
        return kind.contains("imap") || kind.contains("pop3") || kind.contains("jmap")
    }

    public var providerTitle: String {
        switch syncKind.lowercased() {
        case "gmail": return "Gmail"
        case "outlook_personal": return "Outlook"
        case "outlook_work": return "Microsoft 365"
        case "imap": return "IMAP"
        case "pop3": return "POP3"
        case "jmap": return "JMAP"
        case "fake": return "Test mailbox"
        default: return provider_kind
        }
    }

    public func config(enabled: Bool? = nil) -> MxrAccountConfigInput {
        MxrAccountConfigInput(
            key: configKey,
            name: name,
            email: email,
            enabled: enabled ?? self.enabled,
            is_default: is_default,
            sync: sync,
            send: send
        )
    }
}

public struct MxrAccountDetailsEnvelope: Codable, Sendable {
    public let accounts: [MxrAccountDetail]
}

public struct MxrAccountConfigInput: Encodable, Sendable, Equatable {
    public let key: String
    public let name: String
    public let email: String
    public let enabled: Bool
    public let is_default: Bool
    public let sync: MxrJSONValue?
    public let send: MxrJSONValue?

    enum CodingKeys: String, CodingKey { case key, name, email, enabled, is_default, sync, send }

    public init(key: String, name: String, email: String, enabled: Bool, is_default: Bool, sync: MxrJSONValue?, send: MxrJSONValue?) {
        self.key = key
        self.name = name
        self.email = email
        self.enabled = enabled
        self.is_default = is_default
        self.sync = sync
        self.send = send
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(key, forKey: .key)
        try c.encode(name, forKey: .name)
        try c.encode(email, forKey: .email)
        try c.encode(enabled, forKey: .enabled)
        try c.encode(is_default, forKey: .is_default)
        try c.encode(sync ?? .null, forKey: .sync)
        try c.encode(send ?? .null, forKey: .send)
    }

    public var authFlow: String {
        let type = sync?["type"]?.stringValue ?? ""
        return type == "outlook_personal" || type == "outlook_work" ? "device" : "auto"
    }

    public static func tokenRefSegment(_ raw: String) -> String {
        let allowed = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_!~'()")
        let encoded = raw.addingPercentEncoding(withAllowedCharacters: allowed) ?? raw
        return encoded.isEmpty ? "account" : encoded
    }

    public static func outlook(email: String, work: Bool, isDefault: Bool) -> MxrAccountConfigInput {
        let fallback = work ? "outlook-work" : "outlook"
        let safe = email.isEmpty ? fallback : email
        let type = work ? "outlook_work" : "outlook_personal"
        let tokenRef = "\(fallback)-\(tokenRefSegment(safe))"
        let provider: MxrJSONValue = .object([
            "type": .string(type),
            "client_id": .null,
            "token_ref": .string(tokenRef)
        ])
        return MxrAccountConfigInput(
            key: "\(fallback)-\(safe)",
            name: safe,
            email: safe,
            enabled: true,
            is_default: isDefault,
            sync: provider,
            send: provider
        )
    }

    public struct ImapForm: Sendable, Equatable {
        public var name: String = ""
        public var email: String = ""
        public var imapHost: String = ""
        public var imapPort: String = "993"
        public var smtpHost: String = ""
        public var smtpPort: String = "587"
        public var username: String = ""
        public var imapUsername: String = ""
        public var password: String = ""
        public var smtpPassword: String = ""

        public init() {}

        public var problem: String? {
            let mail = email.trimmingCharacters(in: .whitespaces)
            if mail.isEmpty || !mail.contains("@") { return "Enter the email address." }
            if imapHost.trimmingCharacters(in: .whitespaces).isEmpty { return "Enter the IMAP server." }
            guard (UInt16(imapPort) ?? 0) > 0 else { return "Enter an IMAP port from 1 to 65535." }
            if smtpHost.trimmingCharacters(in: .whitespaces).isEmpty { return "Enter the SMTP server." }
            guard (UInt16(smtpPort) ?? 0) > 0 else { return "Enter an SMTP port from 1 to 65535." }
            if password.isEmpty { return "Enter the password." }
            return nil
        }
    }

    public static func imap(_ form: ImapForm, isDefault: Bool) -> MxrAccountConfigInput {
        let email = form.email.trimmingCharacters(in: .whitespaces)
        let user = form.username.trimmingCharacters(in: .whitespaces).isEmpty ? email : form.username.trimmingCharacters(in: .whitespaces)
        let imapUser = form.imapUsername.trimmingCharacters(in: .whitespaces).isEmpty ? user : form.imapUsername.trimmingCharacters(in: .whitespaces)
        let separateSmtp = !form.smtpPassword.isEmpty
        let imapRef = "imap:\(email)"
        let smtpRef = separateSmtp ? "smtp:\(email)" : imapRef
        let name = form.name.trimmingCharacters(in: .whitespaces)
        return MxrAccountConfigInput(
            key: "imap-\(email)",
            name: name.isEmpty ? email : name,
            email: email,
            enabled: true,
            is_default: isDefault,
            sync: .object([
                "type": .string("imap"),
                "host": .string(form.imapHost.trimmingCharacters(in: .whitespaces)),
                "port": .int(Int64(form.imapPort) ?? 993),
                "username": .string(imapUser),
                "password_ref": .string(imapRef),
                "password": .string(form.password),
                "auth_required": .bool(true),
                "use_tls": .bool(true),
                "max_connections": .int(4)
            ]),
            send: .object([
                "type": .string("smtp"),
                "host": .string(form.smtpHost.trimmingCharacters(in: .whitespaces)),
                "port": .int(Int64(form.smtpPort) ?? 587),
                "username": .string(user),
                "password_ref": .string(smtpRef),
                "password": .string(separateSmtp ? form.smtpPassword : form.password),
                "auth_required": .bool(true),
                "use_tls": .bool(true)
            ])
        )
    }
}

public struct MxrAccountOperationStep: Codable, Sendable, Equatable {
    public let ok: Bool
    public let detail: String
}

public struct MxrAccountOperationResult: Codable, Sendable, Equatable {
    public let ok: Bool
    public let saved: Bool
    public let summary: String
    public let save: MxrAccountOperationStep?
    public let auth: MxrAccountOperationStep?
    public let sync: MxrAccountOperationStep?
    public let send: MxrAccountOperationStep?

    enum CodingKeys: String, CodingKey { case ok, saved, summary, save, auth, sync, send }

    public init(ok: Bool, saved: Bool = false, summary: String, save: MxrAccountOperationStep? = nil, auth: MxrAccountOperationStep? = nil, sync: MxrAccountOperationStep? = nil, send: MxrAccountOperationStep? = nil) {
        self.ok = ok
        self.saved = saved
        self.summary = summary
        self.save = save
        self.auth = auth
        self.sync = sync
        self.send = send
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        ok = try c.decodeIfPresent(Bool.self, forKey: .ok) ?? false
        saved = try c.decodeIfPresent(Bool.self, forKey: .saved) ?? false
        summary = try c.decodeIfPresent(String.self, forKey: .summary) ?? ""
        save = try c.decodeIfPresent(MxrAccountOperationStep.self, forKey: .save)
        auth = try c.decodeIfPresent(MxrAccountOperationStep.self, forKey: .auth)
        sync = try c.decodeIfPresent(MxrAccountOperationStep.self, forKey: .sync)
        send = try c.decodeIfPresent(MxrAccountOperationStep.self, forKey: .send)
    }

    public var failedSteps: [(String, String)] {
        [("Save", save), ("Sign in", auth), ("Sync", sync), ("Send", send)].compactMap { title, step in
            guard let step, !step.ok else { return nil }
            return (title, step.detail)
        }
    }
}

public struct MxrAccountOperationEnvelope: Codable, Sendable {
    public let result: MxrAccountOperationResult
}

public struct MxrAuthSession: Codable, Sendable, Equatable {
    public let session_id: String
    public let state: String
    public let auth_url: String?
    public let user_code: String?
    public let verification_uri: String?
    public let poll_interval_secs: UInt64?
    public let message: String?
    public let error: String?

    public init(
        session_id: String,
        state: String,
        auth_url: String? = nil,
        user_code: String? = nil,
        verification_uri: String? = nil,
        poll_interval_secs: UInt64? = nil,
        message: String? = nil,
        error: String? = nil
    ) {
        self.session_id = session_id
        self.state = state
        self.auth_url = auth_url
        self.user_code = user_code
        self.verification_uri = verification_uri
        self.poll_interval_secs = poll_interval_secs
        self.message = message
        self.error = error
    }

    public var isTerminal: Bool {
        state == "authorized" || state == "failed" || state == "cancelled"
    }

    public var signInURL: URL? {
        (verification_uri ?? auth_url).flatMap(URL.init(string:))
    }

    public func statusLine(provider: String) -> String {
        switch state {
        case "starting":
            return "Starting \(provider) sign-in."
        case "waiting_for_user":
            return user_code == nil
                ? "Approve access on the \(provider) page. This screen updates on its own."
                : "Enter the code on the \(provider) page, then come back here."
        case "authorized":
            return "Access approved. Finish to save the account."
        case "failed":
            let reason = error.map { ": \($0)" } ?? "."
            return "Sign-in failed\(reason) Start over to try again."
        case "cancelled":
            return "Sign-in was cancelled. Start over to try again."
        default:
            return "Waiting for sign-in to finish."
        }
    }
}

public struct MxrAuthSessionEnvelope: Codable, Sendable {
    public let session: MxrAuthSession
}

public struct MxrAccountAddressItem: Codable, Sendable, Equatable, Identifiable {
    public let email: String
    public let is_primary: Bool

    public var id: String { email }

    enum CodingKeys: String, CodingKey { case email, is_primary }

    public init(email: String, is_primary: Bool) {
        self.email = email
        self.is_primary = is_primary
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        email = try c.decode(String.self, forKey: .email)
        is_primary = try c.decodeIfPresent(Bool.self, forKey: .is_primary) ?? false
    }
}

public struct MxrAccountAddressesEnvelope: Codable, Sendable {
    public let addresses: [MxrAccountAddressItem]
}
