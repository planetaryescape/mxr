import CryptoKit
import Foundation
import os

public enum MxrAPIError: Error, LocalizedError, Sendable, Equatable {
    case invalidURL
    case unauthorized(String)
    case workspaceConflict(String)
    case protocolMismatch(serverVersion: Int, requiredMin: Int)
    case serverError(status: Int, code: String?, message: String)
    case unreachable(String)
    case decodingFailed(String)
    case pairingPending
    case pairingRejected
    case pairingExpired
    case permissionRequired(MxrPermissionRequired)

    public var errorDescription: String? {
        switch self {
        case .invalidURL:
            return "Enter a valid server address, such as https://mxr.example.com."
        case .unauthorized(let msg):
            return msg.isEmpty ? "The server did not accept this access key." : msg
        case .workspaceConflict(let msg):
            return msg.isEmpty ? "The server workspace changed. Refresh to continue." : msg
        case .protocolMismatch(let serverVersion, let requiredMin):
            return "This server uses protocol \(serverVersion). The app needs protocol \(requiredMin) or later."
        case .serverError(_, _, let message):
            return message
        case .unreachable(let host):
            return "No mxr server answered at \(host)."
        case .decodingFailed(let detail):
            return "Could not read the server response: \(detail)"
        case .pairingPending:
            return "Waiting for approval on your computer."
        case .pairingRejected:
            return "The computer turned this request down."
        case .pairingExpired:
            return "This request expired after 10 minutes."
        case .permissionRequired(let permission):
            return permission.message
        }
    }
}

public struct PairingDraftSecrets: Sendable {
    public let mailSecret: String
    public let cleanupSecret: String
    public let mailVerifier: String
    public let cleanupVerifier: String

    public static func generate() -> PairingDraftSecrets {
        let mail = randomHex64()
        let cleanup = randomHex64()
        return PairingDraftSecrets(
            mailSecret: mail,
            cleanupSecret: cleanup,
            mailVerifier: sha256Hex(mail),
            cleanupVerifier: sha256Hex(cleanup)
        )
    }

    private static func randomHex64() -> String {
        var bytes = [UInt8](repeating: 0, count: 32)
        _ = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        return bytes.map { String(format: "%02x", $0) }.joined()
    }

    private static func sha256Hex(_ input: String) -> String {
        let digest = SHA256.hash(data: Data(input.utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }
}

public actor MxrAPIClient {
    public static let minSupportedProtocol = 36
    public static let expectedProtocol = 39
    public static let protocolHeader = "x-mxr-protocol"

    private let credentialStorage: OSAllocatedUnfairLock<MxrCredentials?>
    private var credentials: MxrCredentials? {
        get { currentCredentials() }
        set { credentialStorage.withLock { $0 = newValue } }
    }
    private let credentialSource: MxrAPIClient?
    private let session: URLSession
    private let decoder: JSONDecoder
    private let encoder: JSONEncoder
    private var inlineETags: [String: String] = [:]
    private var workspaceObserver: (@Sendable (MxrCredentials) -> Void)?

    public init(credentials: MxrCredentials? = nil, protocolClasses: [AnyClass]? = nil) {
        self.credentialStorage = OSAllocatedUnfairLock(initialState: credentials)
        self.credentialSource = nil
        let config = URLSessionConfiguration.default
        if let protocolClasses { config.protocolClasses = protocolClasses }
        config.timeoutIntervalForRequest = 20
        config.timeoutIntervalForResource = 60
        config.httpCookieAcceptPolicy = .never
        config.httpShouldSetCookies = false
        self.session = URLSession(configuration: config)
        self.decoder = MxrJSON.makeDecoder()
        self.encoder = MxrJSON.makeEncoder()
    }

    init(boundTo credentials: MxrCredentials, sharingTransportWith source: MxrAPIClient) {
        self.credentialStorage = OSAllocatedUnfairLock(initialState: credentials)
        self.credentialSource = source
        self.session = source.session
        self.decoder = MxrJSON.makeDecoder()
        self.encoder = MxrJSON.makeEncoder()
    }

    private func checkBinding() throws {
        guard let credentialSource else { return }
        guard let credentials, let active = credentialSource.currentCredentials(),
              active.cacheNamespace == credentials.cacheNamespace, active.accessToken == credentials.accessToken else {
            throw MxrAPIError.unauthorized("The connected mailbox changed.")
        }
    }

    public func updateCredentials(_ newCredentials: MxrCredentials?) {
        self.credentials = newCredentials
    }

    public func observeWorkspaceChanges(_ observer: (@Sendable (MxrCredentials) -> Void)?) {
        workspaceObserver = observer
    }

    public nonisolated func currentCredentials() -> MxrCredentials? {
        credentialStorage.withLock { $0 }
    }

    public static func normalizeBaseURL(_ raw: String) throws -> URL {
        var trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        while trimmed.hasSuffix("/") {
            trimmed.removeLast()
        }
        if !trimmed.contains("://") {
            let isLocal = trimmed.hasPrefix("127.0.0.1") || trimmed.hasPrefix("localhost") || trimmed.hasPrefix("[::1]")
            trimmed = (isLocal ? "http://" : "https://") + trimmed
        }
        guard let url = URL(string: trimmed), let host = url.host, !host.isEmpty else {
            throw MxrAPIError.invalidURL
        }
        return url
    }

    public static func validateAccessKeyShape(_ raw: String) -> String? {
        let key = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if key.isEmpty { return "Paste an access key from your server." }
        if key.contains(":") {
            let parts = key.split(separator: ":", maxSplits: 1).map(String.init)
            guard parts.count == 2 else { return "Key must look like client-id:64-hex-secret." }
            let id = parts[0]
            let secret = parts[1]
            if id.isEmpty || id.hasPrefix("browser:") {
                return "The client ID before the colon is not valid."
            }
            let hexSet = CharacterSet(charactersIn: "0123456789abcdef")
            if secret.count != 64 || secret.unicodeScalars.contains(where: { !hexSet.contains($0) }) {
                return "The secret after the colon must be 64 lowercase hex characters."
            }
            return nil
        }
        return nil
    }

    public func checkHealth(serverURL: String) async throws -> MxrHealthResponse {
        let base = try Self.normalizeBaseURL(serverURL)
        var req = URLRequest(url: base.appendingPathComponent("api/v1/health"))
        req.httpMethod = "GET"
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        let (data, _) = try await performRaw(req, baseHost: base.host ?? serverURL, captureWorkspace: false)
        let health = try decode(MxrHealthResponse.self, from: data)
        if health.protocol_version < Self.minSupportedProtocol {
            throw MxrAPIError.protocolMismatch(
                serverVersion: health.protocol_version,
                requiredMin: Self.minSupportedProtocol
            )
        }
        return health
    }

    public func fetchLocalDebugToken(serverURL: String) async throws -> String {
        let base = try Self.normalizeBaseURL(serverURL)
        var req = URLRequest(url: base.appendingPathComponent("api/v1/auth/local-token"))
        req.httpMethod = "GET"
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        let (data, _) = try await performRaw(req, baseHost: base.host ?? serverURL, captureWorkspace: false)
        struct LocalTokenPayload: Decodable { let token: String }
        return try decode(LocalTokenPayload.self, from: data).token
    }

    public func authenticate(serverURL: String, accessToken: String, deviceName: String) async throws -> MxrCredentials {
        let base = try Self.normalizeBaseURL(serverURL)
        let cleanToken = accessToken.trimmingCharacters(in: .whitespacesAndNewlines)
        let candidateClientID = cleanToken.contains(":") ? String(cleanToken.split(separator: ":", maxSplits: 1)[0]) : nil
        let initial = MxrCredentials(
            serverURL: base.absoluteString,
            accessToken: cleanToken,
            deviceName: deviceName,
            clientID: candidateClientID
        )
        self.credentials = initial

        do {
            let ready: MxrRemoteReadyResponse = try await get("/api/v1/remote/ready")
            if ready.protocol_version < Self.minSupportedProtocol {
                throw MxrAPIError.protocolMismatch(
                    serverVersion: ready.protocol_version,
                    requiredMin: Self.minSupportedProtocol
                )
            }
            let updated = MxrCredentials(
                serverURL: base.absoluteString,
                accessToken: cleanToken,
                deviceName: deviceName,
                clientID: ready.client_id.isEmpty ? candidateClientID : ready.client_id,
                cleanupSecret: nil,
                workspaceID: ready.workspace.workspace_id,
                recoveryGeneration: ready.workspace.recovery_generation,
                capabilities: ready.capabilities.isEmpty
                    ? ["mail_read", "mail_send", "mail_triage", "mail_ai"]
                    : ready.capabilities,
                isSampleMode: false
            )
            self.credentials = updated
            return updated
        } catch let err as MxrAPIError {
            if case .serverError(let status, _, _) = err, status == 404 {
                let statusResp: MxrAdminStatusResponse = try await get("/api/v1/admin/status")
                if let pv = statusResp.protocol_version, pv < Self.minSupportedProtocol {
                    throw MxrAPIError.protocolMismatch(serverVersion: pv, requiredMin: Self.minSupportedProtocol)
                }
                var wid = self.credentials?.workspaceID
                var gen = self.credentials?.recoveryGeneration
                if wid == nil {
                    struct WsEnv: Decodable { let workspace: MxrWorkspaceIdentity }
                    if let ws: WsEnv = try? await get("/api/v1/mail/archive-operations/workspace") {
                        wid = ws.workspace.workspace_id
                        gen = ws.workspace.recovery_generation
                    }
                }
                let updated = MxrCredentials(
                    serverURL: base.absoluteString,
                    accessToken: cleanToken,
                    deviceName: deviceName,
                    clientID: candidateClientID,
                    workspaceID: wid,
                    recoveryGeneration: gen,
                    capabilities: ["mail_read", "mail_send", "mail_triage", "mail_ai"],
                    isSampleMode: false
                )
                self.credentials = updated
                return updated
            }
            throw err
        }
    }

    public func startPairing(
        serverURL: String,
        deviceName: String,
        capabilities: [String],
        secrets: PairingDraftSecrets
    ) async throws -> MxrPendingPairing {
        let base = try Self.normalizeBaseURL(serverURL)
        struct Body: Encodable {
            let action = "StartPairing"
            let name: String
            let capabilities: [String]
            let mail_verifier: String
            let cleanup_verifier: String
        }
        var req = URLRequest(url: base.appendingPathComponent("api/v1/remote/pairings"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        req.httpBody = try encoder.encode(Body(
            name: deviceName,
            capabilities: capabilities,
            mail_verifier: secrets.mailVerifier,
            cleanup_verifier: secrets.cleanupVerifier
        ))
        let (data, _) = try await performRaw(req, baseHost: base.host ?? serverURL, captureWorkspace: false)
        let env = try decode(MxrPairingOuterEnvelope.self, from: data)
        if let pairing = env.response?.pairing {
            return pairing
        }
        throw MxrAPIError.decodingFailed("Missing pairing payload.")
    }

    public func claimPairing(
        serverURL: String,
        requestID: String,
        secrets: PairingDraftSecrets
    ) async throws -> MxrRegisteredClient {
        let base = try Self.normalizeBaseURL(serverURL)
        struct Body: Encodable {
            let action = "ClaimPairing"
            let request_id: String
            let mail_secret: String
            let cleanup_secret: String
        }
        var req = URLRequest(url: base.appendingPathComponent("api/v1/remote/pairings"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        req.httpBody = try encoder.encode(Body(
            request_id: requestID,
            mail_secret: secrets.mailSecret,
            cleanup_secret: secrets.cleanupSecret
        ))
        do {
            let (data, _) = try await performRaw(req, baseHost: base.host ?? serverURL, captureWorkspace: false)
            let env = try decode(MxrPairingOuterEnvelope.self, from: data)
            if let client = env.response?.client {
                return client
            }
            if let status = env.response?.status?.lowercased() {
                if status.contains("reject") || status.contains("denied") { throw MxrAPIError.pairingRejected }
                if status.contains("expir") { throw MxrAPIError.pairingExpired }
            }
            throw MxrAPIError.pairingPending
        } catch let err as MxrAPIError {
            if case .serverError(_, let code, let message) = err {
                let lower = ((code ?? "") + " " + message).lowercased()
                if lower.contains("pending") || lower.contains("not approved") || lower.contains("awaiting") {
                    throw MxrAPIError.pairingPending
                }
                if lower.contains("reject") || lower.contains("denied") {
                    throw MxrAPIError.pairingRejected
                }
                if lower.contains("expir") {
                    throw MxrAPIError.pairingExpired
                }
            }
            throw err
        }
    }

    public func abandonPairing(serverURL: String, requestID: String, cleanupSecret: String) async {
        guard let base = try? Self.normalizeBaseURL(serverURL) else { return }
        struct Body: Encodable {
            let action = "AbandonPairing"
            let request_id: String
            let cleanup_secret: String
        }
        var req = URLRequest(url: base.appendingPathComponent("api/v1/remote/self/deregister"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? encoder.encode(Body(request_id: requestID, cleanup_secret: cleanupSecret))
        _ = try? await session.data(for: req)
    }

    public func deregisterSelf() async {
        guard let creds = credentials,
              let clientID = creds.clientID,
              let cleanupSecret = creds.cleanupSecret,
              let base = try? Self.normalizeBaseURL(creds.serverURL) else { return }
        struct Body: Encodable {
            let action = "Cleanup"
            let client_id: String
            let cleanup_secret: String
        }
        var req = URLRequest(url: base.appendingPathComponent("api/v1/remote/self/deregister"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? encoder.encode(Body(client_id: clientID, cleanup_secret: cleanupSecret))
        _ = try? await session.data(for: req)
    }

    public func fetchAccounts() async throws -> [MxrAccountSummary] {
        let env: MxrAccountsEnvelope = try await get("/api/v1/platform/accounts")
        return env.accounts
    }

    public func fetchFreshness(accountID: String? = nil) async throws -> MxrFreshnessData {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrFreshnessEnvelope = try await get("/api/v1/mail/freshness", query: query)
        return env.freshness
    }

    public func fetchRail() async throws -> MxrRailData {
        let env: MxrRailEnvelope = try await get("/api/v1/mail/rail")
        return env.rail
    }

    public func triggerSync() async throws {
        struct Empty: Encodable {}
        struct OK: Decodable { let ok: Bool? }
        let _: OK = try await post("/api/v1/mail/sync", body: Empty())
    }

    public func fetchNow(accountID: String? = nil) async throws -> MxrNowData {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrNowEnvelope = try await get("/api/v1/mail/now", query: query)
        return env.now
    }

    public func dismissImportance(messageIDs: [String], threadIDs: [String]) async throws {
        struct Body: Encodable {
            let message_ids: [String]
            let thread_ids: [String]
        }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post(
            "/api/v1/mail/now/breakthroughs/dismiss",
            body: Body(message_ids: messageIDs, thread_ids: threadIDs)
        )
    }

    public func fetchCodes(accountID: String? = nil, limit: Int = 5) async throws -> [MxrOneTimeCode] {
        var query = [URLQueryItem(name: "limit", value: String(limit))]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrCodesEnvelope = try await get("/api/v1/mail/codes", query: query)
        return env.codes
    }

    public func fetchMessages(
        accountID: String? = nil,
        turn: String? = nil,
        unread: Bool = false,
        pastPace: Bool = false
    ) async throws -> MxrMessagesData {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        if let turn { query.append(URLQueryItem(name: "turn", value: turn)) }
        if unread { query.append(URLQueryItem(name: "unread", value: "true")) }
        if pastPace { query.append(URLQueryItem(name: "pace", value: "true")) }
        let env: MxrMessagesEnvelope = try await get("/api/v1/mail/people", query: query)
        return env.messages
    }

    public func setPersonPinned(accountID: String, email: String, pinned: Bool) async throws {
        struct Body: Encodable { let account_id: String; let email: String }
        struct Resp: Decodable { let kind: String? }
        let path = pinned ? "/api/v1/mail/cadence/watch" : "/api/v1/mail/cadence/unwatch"
        let _: Resp = try await post(path, body: Body(account_id: accountID, email: email))
    }

    public func fetchScreenerQueue(accountID: String, limit: Int = 100, allSenders: Bool = false) async throws -> [MxrScreenerQueueEntry] {
        var query = [
            URLQueryItem(name: "account_id", value: accountID),
            URLQueryItem(name: "limit", value: String(limit))
        ]
        if allSenders { query.append(URLQueryItem(name: "all_senders", value: "true")) }
        let env: MxrScreenerQueueEnvelope = try await get("/api/v1/mail/screener/queue", query: query)
        return env.entries.map { $0.withAccountID(accountID) }
    }

    public func setScreenerDecision(accountID: String, senderEmail: String, disposition: String) async throws {
        struct Body: Encodable { let account_id: String; let sender_email: String; let disposition: String }
        struct Resp: Decodable { let kind: String?; let ok: Bool? }
        let _: Resp = try await post(
            "/api/v1/mail/screener/decisions",
            body: Body(account_id: accountID, sender_email: senderEmail, disposition: disposition)
        )
    }

    public func fetchPersonPage(person: String, accountID: String? = nil, topicID: String? = nil) async throws -> MxrPersonPageData {
        var query = [
            URLQueryItem(name: "person", value: person),
            URLQueryItem(name: "conversation", value: "true")
        ]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        if let topicID { query.append(URLQueryItem(name: "topic", value: topicID)) }
        let env: MxrPersonPageEnvelope = try await get("/api/v1/mail/people/page", query: query)
        return env.page
    }

    public func ackPerson(threadID: String, dryRun: Bool, previewToken: String? = nil) async throws -> MxrAckPlan {
        struct Body: Encodable {
            let thread_id: String
            let dry_run: Bool
            let preview_token: String?
        }
        let env: MxrAckEnvelope = try await post(
            "/api/v1/mail/people/ack",
            body: Body(thread_id: threadID, dry_run: dryRun, preview_token: previewToken)
        )
        return env.ack
    }

    public func fetchTodos(accountID: String? = nil) async throws -> MxrTodoRunwayData {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrTodoRunwayEnvelope = try await get("/api/v1/mail/todos", query: query)
        return env.runway
    }

    public func fetchTodoCatchup(accountID: String? = nil) async throws -> MxrTodoCatchupData {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrTodoCatchupEnvelope = try await get("/api/v1/mail/todos/catchup", query: query)
        return env.catchup
    }

    public func setTodoCatchup(accountID: String? = nil, decision: String, todoIDs: [String] = []) async throws {
        struct DecisionPayload: Encodable {
            let decision: String
            let todo_ids: [String]?
        }
        struct Body: Encodable {
            let account_id: String?
            let decision: DecisionPayload
            let dry_run: Bool
        }
        struct Resp: Decodable { let kind: String? }
        let ids: [String]? = decision == "let_go_all" ? nil : todoIDs
        let _: Resp = try await post(
            "/api/v1/mail/todos/catchup",
            body: Body(
                account_id: accountID,
                decision: DecisionPayload(decision: decision, todo_ids: ids),
                dry_run: false
            )
        )
    }

    public func setTodoState(todoIDs: [String], action: String, dryRun: Bool = false) async throws -> MxrTodoChangeData {
        struct Body: Encodable {
            let todo_ids: [String]
            let action: String
            let dry_run: Bool
        }
        let env: MxrTodoChangeEnvelope = try await post(
            "/api/v1/mail/todos/state",
            body: Body(todo_ids: todoIDs, action: action, dry_run: dryRun)
        )
        return env.change
    }

    public func scheduleTodo(todoID: String, when: String, timeZone: String = TimeZone.current.identifier) async throws -> MxrTodoChangeData {
        struct Body: Encodable {
            let when: String
            let time_zone: String
            let dry_run: Bool
        }
        let env: MxrTodoChangeEnvelope = try await post(
            segments: ["api", "v1", "mail", "todos", todoID, "schedule"],
            body: Body(when: when, time_zone: timeZone, dry_run: false)
        )
        return env.change
    }

    public func createTodo(messageID: String, title: String, due: String?) async throws -> MxrTodoChangeData {
        struct Body: Encodable {
            let message_id: String
            let title: String
            let due: String?
            let time_zone: String
            let dry_run: Bool
        }
        let env: MxrTodoChangeEnvelope = try await post(
            "/api/v1/mail/todos",
            body: Body(message_id: messageID, title: title, due: due, time_zone: TimeZone.current.identifier, dry_run: false)
        )
        return env.change
    }

    public func correctTodo(todoID: String, reason: String) async throws -> MxrTodoChangeData {
        struct Body: Encodable {
            let reason: String
            let dry_run: Bool
        }
        let env: MxrTodoChangeEnvelope = try await post(
            segments: ["api", "v1", "mail", "todos", todoID, "correct"],
            body: Body(reason: reason, dry_run: false)
        )
        return env.change
    }

    public func editTodo(todoID: String, field: String, value: String) async throws -> MxrTodoChangeData {
        struct Edit: Encodable { let field: String; let value: String }
        struct Body: Encodable { let edits: [Edit]; let time_zone: String; let dry_run: Bool }
        let env: MxrTodoChangeEnvelope = try await post(
            segments: ["api", "v1", "mail", "todos", todoID, "edit"],
            body: Body(edits: [Edit(field: field, value: value)], time_zone: TimeZone.current.identifier, dry_run: false)
        )
        return env.change
    }

    public func fetchUpdates(accountID: String? = nil) async throws -> MxrUpdatesDigestData {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrUpdatesEnvelope = try await get("/api/v1/mail/updates", query: query)
        return env.digest
    }

    public func letGoUpdates(
        accountID: String?,
        sourceKey: String?,
        cut: Date? = nil,
        selectionToken: String?,
        dryRun: Bool
    ) async throws -> MxrUpdatesLetGoData {
        struct Body: Encodable {
            let account_id: String?
            let cut: Date?
            let source_key: String?
            let selection_token: String?
            let dry_run: Bool
        }
        let env: MxrUpdatesLetGoEnvelope = try await post(
            "/api/v1/mail/updates/let-go",
            body: Body(
                account_id: accountID,
                cut: cut,
                source_key: sourceKey,
                selection_token: selectionToken,
                dry_run: dryRun
            )
        )
        return env.result
    }

    public func markModeRowSeen(
        accountID: String,
        mode: String,
        rowID: String,
        revision: String
    ) async throws {
        struct Body: Encodable {
            let account_id: String
            let mode: String
            let row_id: String
            let revision: String
            let dry_run: Bool
        }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post(
            "/api/v1/mail/rows/seen",
            body: Body(account_id: accountID, mode: mode, row_id: rowID, revision: revision, dry_run: false)
        )
    }

    public func tuneUpdateSource(accountID: String?, source: String, setting: String) async throws {
        struct Body: Encodable {
            let account_id: String?
            let source: String
            let setting: String
            let dry_run: Bool
        }
        struct EmptyResp: Decodable {}
        let _: EmptyResp = try await post(
            "/api/v1/mail/updates/sources",
            body: Body(account_id: accountID, source: source, setting: setting, dry_run: false)
        )
    }

    public func fetchReading(accountID: String? = nil) async throws -> MxrReadingEditionData {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrReadingEnvelope = try await get("/api/v1/mail/reading", query: query)
        return env.edition
    }

    public func fetchReadingItem(itemKey: String) async throws -> MxrReadingItemDetail {
        let env: MxrReadingItemEnvelope = try await get(segments: ["api", "v1", "mail", "reading", "items", itemKey])
        return env.item
    }

    public func setReadingLater(itemKeys: [String], later: Bool) async throws {
        struct Body: Encodable {
            let item_keys: [String]
            let later: Bool
            let dry_run: Bool
        }
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post("/api/v1/mail/reading/later", body: Body(item_keys: itemKeys, later: later, dry_run: false))
    }

    public func recordReadingEngagement(itemKey: String, progress: Double) async {
        struct Body: Encodable {
            let item_key: String
            let opened: Bool
            let progress: Double
        }
        struct Resp: Decodable { let kind: String? }
        let _: Resp? = try? await post("/api/v1/mail/reading/engagement", body: Body(item_key: itemKey, opened: true, progress: progress))
    }

    public func fetchRecords(accountID: String? = nil, kind: String? = nil) async throws -> MxrRecordLedgerData {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        if let kind, !kind.isEmpty { query.append(URLQueryItem(name: "kind", value: kind)) }
        let env: MxrRecordLedgerEnvelope = try await get("/api/v1/mail/records", query: query)
        return env.ledger
    }

    public func fetchRecordDetail(recordID: String) async throws -> MxrRecordItem {
        let env: MxrRecordEnvelope = try await get(segments: ["api", "v1", "mail", "records", recordID])
        return env.record
    }

    public func fetchRecordSubscriptions(accountID: String? = nil) async throws -> MxrRecordSubscriptionsData {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrRecordSubscriptionsEnvelope = try await get("/api/v1/mail/records/subscriptions", query: query)
        return env.subscriptions
    }

    public func askRecords(query text: String, accountID: String? = nil) async throws -> MxrRecordAnswerData {
        var query = [URLQueryItem(name: "q", value: text), URLQueryItem(name: "fallback", value: "true")]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrRecordAnswerEnvelope = try await get("/api/v1/mail/records/answer", query: query)
        return env.answer
    }

    public func fetchArrivals(accountID: String? = nil, markSeen: Bool = false) async throws -> MxrArrivalsData {
        var query: [URLQueryItem] = []
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        if markSeen { query.append(URLQueryItem(name: "mark_seen", value: "true")) }
        let env: MxrArrivalsEnvelope = try await get("/api/v1/mail/arrivals", query: query)
        return env.arrivals
    }

    public func fetchArrivalsList(bucket: String? = nil, accountID: String? = nil, limit: Int = 200) async throws -> MxrArrivalListData {
        var query = [URLQueryItem(name: "limit", value: String(limit))]
        if let bucket { query.append(URLQueryItem(name: "bucket", value: bucket)) }
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrArrivalListEnvelope = try await get("/api/v1/mail/arrivals/list", query: query)
        return env.list
    }

    public func fetchCorrections(accountID: String? = nil) async throws -> [MxrCorrectionItem] {
        var query = [URLQueryItem(name: "limit", value: "50")]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrCorrectionsEnvelope = try await get("/api/v1/mail/corrections", query: query)
        return env.corrections
    }

    public func moveMessageToMode(messageID: String, mode: String, sender: Bool = false) async throws -> MxrMoveOutcome {
        struct Body: Encodable {
            let mode: String
            let sender: Bool
            let dry_run: Bool
        }
        let env: MxrMoveOutcomeEnvelope = try await post(
            segments: ["api", "v1", "mail", "messages", messageID, "move"],
            body: Body(mode: mode, sender: sender, dry_run: false)
        )
        return env.outcome
    }

    public func undoMove(correctionID: Int64) async throws {
        struct Empty: Encodable {}
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post(segments: ["api", "v1", "mail", "moves", String(correctionID), "undo"], body: Empty())
    }

    public func markModeDone(mode: String, threadIDs: [String]) async throws -> MxrModeDoneEnvelope {
        struct Body: Encodable {
            let thread_ids: [String]
            let dry_run: Bool
        }
        return try await post(segments: ["api", "v1", "mail", "modes", mode, "done"], body: Body(thread_ids: threadIDs, dry_run: false))
    }

    public func fetchThreadModes(threadID: String) async throws -> MxrThreadModes? {
        let env: MxrModeMembershipEnvelope = try await get(
            "/api/v1/mail/modes/membership",
            query: [URLQueryItem(name: "thread_id", value: threadID)]
        )
        return env.threads.first
    }

    public func fetchMailbox(
        lensKind: String = "inbox",
        labelID: String? = nil,
        accountID: String? = nil,
        limit: Int = 50,
        offset: Int = 0
    ) async throws -> MxrMailboxResponse {
        let query = try Self.mailboxQuery(lensKind: lensKind, labelID: labelID, accountID: accountID, limit: limit, offset: offset)
        return try await get("/api/v1/mail/mailbox", query: query)
    }

    public static func mailboxQuery(
        lensKind: String,
        labelID: String? = nil,
        accountID: String? = nil,
        limit: Int = 50,
        offset: Int = 0
    ) throws -> [URLQueryItem] {
        let serverKind = mailboxServerLensKind(lensKind, labelID: labelID)
        if serverKind == "label" && (labelID ?? "").isEmpty {
            throw MxrAPIError.serverError(status: 404, code: "mailbox_not_found", message: "This mailbox is not on the server.")
        }
        var query = [
            URLQueryItem(name: "lens_kind", value: serverKind),
            URLQueryItem(name: "view", value: "threads"),
            URLQueryItem(name: "limit", value: String(limit)),
            URLQueryItem(name: "offset", value: String(offset))
        ]
        if let labelID { query.append(URLQueryItem(name: Self.mailboxLensParameter(serverKind), value: labelID)) }
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        return query
    }

    public static func mailboxServerLensKind(_ lensKind: String, labelID: String?) -> String {
        switch lensKind {
        case "sent", "spam", "trash": "label"
        case "starred": labelID == nil ? "starred" : "label"
        default: lensKind
        }
    }

    public static func mailboxLensParameter(_ lensKind: String) -> String {
        switch lensKind {
        case "category": "category_id"
        case "saved_search": "saved_search"
        default: "label_id"
        }
    }

    public func fetchThread(threadID: String, limit: Int = 50) async throws -> MxrThreadResponse {
        try await get(
            segments: ["api", "v1", "mail", "threads", threadID],
            query: [URLQueryItem(name: "limit", value: String(limit))]
        )
    }

    public func fetchInlineImage(messageID: String, source: String) async throws -> (Data, String)? {
        guard let creds = credentials else { return nil }
        let base = try Self.normalizeBaseURL(creds.serverURL)
        let url = try Self.buildURL(
            base: base,
            pathSegments: ["api", "v1", "mail", "messages", messageID, "inline-image"],
            query: [URLQueryItem(name: "source", value: source)]
        )
        var req = URLRequest(url: url)
        req.httpMethod = "GET"
        req.setValue("Bearer \(creds.accessToken)", forHTTPHeaderField: "Authorization")
        let cacheKey = "\(messageID)::\(source)"
        if let etag = inlineETags[cacheKey] {
            req.setValue(etag, forHTTPHeaderField: "If-None-Match")
        }
        let (data, response) = try await session.data(for: req)
        guard let http = response as? HTTPURLResponse else { return nil }
        if http.statusCode == 304 { return nil }
        guard (200...299).contains(http.statusCode) else { return nil }
        if let etag = http.value(forHTTPHeaderField: "ETag") {
            if inlineETags.count >= 200, inlineETags[cacheKey] == nil {
                inlineETags.removeAll(keepingCapacity: true)
            }
            inlineETags[cacheKey] = etag
        }
        let mime = http.value(forHTTPHeaderField: "Content-Type") ?? "image/png"
        return (data, mime)
    }

    public func downloadAttachment(messageID: String, attachmentID: String) async throws -> (Data, String, String) {
        struct MetaBody: Encodable {
            let message_id: String
            let attachment_id: String
        }
        let meta: MxrAttachmentTransferMeta = try await post(
            "/api/v1/mail/attachments/transfer/metadata",
            body: MetaBody(message_id: messageID, attachment_id: attachmentID)
        )
        guard meta.message_id == messageID, meta.attachment_id == attachmentID, meta.max_chunk_bytes > 0 else {
            throw MxrAPIError.decodingFailed("Invalid attachment details.")
        }
        var assembled = Data()
        var offset: UInt64 = 0
        while offset < meta.length_bytes {
            try Task.checkCancellation()
            let chunkLen = min(meta.max_chunk_bytes, meta.length_bytes - offset)
            let chunk: MxrAttachmentChunk = try await get(
                "/api/v1/mail/attachments/transfer/chunk",
                query: [
                    URLQueryItem(name: "message_id", value: messageID),
                    URLQueryItem(name: "attachment_id", value: attachmentID),
                    URLQueryItem(name: "offset", value: String(offset)),
                    URLQueryItem(name: "length", value: String(chunkLen))
                ]
            )
            guard chunk.message_id == messageID, chunk.attachment_id == attachmentID, chunk.offset == offset,
                  let bytes = Data(base64Encoded: chunk.data_base64), UInt64(bytes.count) == chunkLen else {
                throw MxrAPIError.decodingFailed("Incomplete attachment. Try the download again.")
            }
            assembled.append(bytes)
            offset += chunkLen
        }
        let digest = SHA256.hash(data: assembled).map { String(format: "%02x", $0) }.joined()
        guard digest == meta.sha256 else {
            throw MxrAPIError.decodingFailed("The downloaded file differs from the original. Try again.")
        }
        return (assembled, meta.filename, meta.mime_type)
    }

    public func mutateRead(messageIDs: [String], read: Bool) async throws -> MxrMutationEnvelope {
        struct Body: Encodable { let message_ids: [String]; let read: Bool }
        return try await post("/api/v1/mail/mutations/read", body: Body(message_ids: messageIDs, read: read))
    }

    public func mutateStar(messageIDs: [String], starred: Bool) async throws -> MxrMutationEnvelope {
        struct Body: Encodable { let message_ids: [String]; let starred: Bool }
        return try await post("/api/v1/mail/mutations/star", body: Body(message_ids: messageIDs, starred: starred))
    }

    public func mutateArchive(messageIDs: [String]) async throws -> MxrMutationEnvelope {
        struct Body: Encodable { let message_ids: [String] }
        return try await post("/api/v1/mail/mutations/archive", body: Body(message_ids: messageIDs))
    }

    public func mutateTrash(messageIDs: [String]) async throws -> MxrMutationEnvelope {
        struct Body: Encodable { let message_ids: [String] }
        return try await post("/api/v1/mail/mutations/trash", body: Body(message_ids: messageIDs))
    }

    public func undoMutation(mutationID: String) async throws {
        struct Body: Encodable { let mutation_id: String }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post("/api/v1/mail/mutations/undo", body: Body(mutation_id: mutationID))
    }

    public func fetchSnoozePresets() async throws -> [MxrSnoozePreset] {
        let env: MxrSnoozePresetsEnvelope = try await get(
            "/api/v1/mail/actions/snooze/presets",
            query: [URLQueryItem(name: "time_zone", value: TimeZone.current.identifier)]
        )
        return env.presets
    }

    public func resolveTimePhrase(_ phrase: String) async throws -> MxrTimeResolveResponse {
        try await get(
            "/api/v1/mail/time/resolve",
            query: [
                URLQueryItem(name: "input", value: phrase),
                URLQueryItem(name: "time_zone", value: TimeZone.current.identifier)
            ]
        )
    }

    public func snoozeMessage(messageID: String, until: String) async throws {
        struct Body: Encodable { let message_id: String; let until: String }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post("/api/v1/mail/actions/snooze", body: Body(message_id: messageID, until: until))
    }

    public func wakeSnoozed(messageID: String) async throws {
        struct Empty: Encodable {}
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post(segments: ["api", "v1", "mail", "snoozed", messageID, "wake"], body: Empty())
    }

    public func fetchSnoozed() async throws -> [MxrSnoozedItem] {
        let env: MxrSnoozedEnvelope = try await get("/api/v1/mail/snoozed")
        return env.snoozed
    }

    public func setReplyLater(messageID: String, flag: Bool) async throws {
        struct Body: Encodable { let flag: Bool }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post(segments: ["api", "v1", "mail", "reply-later", messageID], body: Body(flag: flag))
    }

    public func fetchDrafts() async throws -> [MxrDraftSummary] {
        let env: MxrDraftsEnvelope = try await get("/api/v1/mail/drafts")
        return env.drafts
    }

    public func startComposeSession(kind: String, messageID: String? = nil, to: String? = nil) async throws -> MxrComposeSession {
        struct Body: Encodable {
            let kind: String
            let message_id: String?
            let to: String?
        }
        let env: MxrComposeSessionEnvelope = try await post(
            "/api/v1/mail/compose/session",
            body: Body(kind: kind, message_id: messageID, to: to),
            requireWorkspace: true
        )
        return env.session
    }

    public func restoreComposeSession(draftID: String) async throws -> MxrComposeSession {
        struct Body: Encodable { let draft_id: String }
        let env: MxrComposeSessionEnvelope = try await post(
            "/api/v1/mail/compose/session/restore",
            body: Body(draft_id: draftID),
            requireWorkspace: true
        )
        return env.session
    }

    public func updateComposeSession(
        draftPath: String,
        accountID: String,
        expectedRevision: Int64?,
        from: String?,
        to: [String],
        cc: [String],
        bcc: [String],
        subject: String,
        body: String,
        attach: [String] = []
    ) async throws -> MxrComposeSession {
        struct Body: Encodable {
            let draft_path: String
            let account_id: String
            let expected_revision: Int64?
            let from: String
            let to: String
            let cc: String
            let bcc: String
            let subject: String
            let body: String
            let attach: [String]
        }
        let env: MxrComposeSessionEnvelope = try await post(
            "/api/v1/mail/compose/session/update",
            body: Body(
                draft_path: draftPath,
                account_id: accountID,
                expected_revision: expectedRevision,
                from: from ?? "",
                to: to.joined(separator: ", "),
                cc: cc.joined(separator: ", "),
                bcc: bcc.joined(separator: ", "),
                subject: subject,
                body: body,
                attach: attach
            ),
            requireWorkspace: true
        )
        return env.session
    }

    public struct MxrUploadedAttachment: Decodable, Sendable, Equatable {
        public let draft_id: String
        public let revision: Int64
        public let path: String
        public let filename: String
        public let size_bytes: UInt64

        public init(draft_id: String, revision: Int64, path: String, filename: String, size_bytes: UInt64) {
            self.draft_id = draft_id
            self.revision = revision
            self.path = path
            self.filename = filename
            self.size_bytes = size_bytes
        }
    }

    public struct MxrDraftAttachmentChunkPlan: Sendable, Equatable {
        public let resourceID: String
        public let sha256Hex: String
        public let totalBytes: UInt64
        public let chunks: [(offset: UInt64, base64: String)]

        public static func == (lhs: MxrDraftAttachmentChunkPlan, rhs: MxrDraftAttachmentChunkPlan) -> Bool {
            lhs.resourceID == rhs.resourceID
                && lhs.sha256Hex == rhs.sha256Hex
                && lhs.totalBytes == rhs.totalBytes
                && lhs.chunks.count == rhs.chunks.count
                && zip(lhs.chunks, rhs.chunks).allSatisfy { $0.offset == $1.offset && $0.base64 == $1.base64 }
        }
    }

    public static let maxAttachmentBytes: Int = 25 * 1024 * 1024
    public static let attachmentChunkBytes: Int = 256 * 1024

    public static func buildAttachmentChunkPlan(
        data: Data,
        resourceID: String = UUID().uuidString.lowercased(),
        chunkSize: Int = attachmentChunkBytes
    ) -> MxrDraftAttachmentChunkPlan {
        let digest = SHA256.hash(data: data)
        let sha256Hex = digest.map { String(format: "%02x", $0) }.joined()
        var chunks: [(offset: UInt64, base64: String)] = []
        let step = max(chunkSize, 1)
        var offset = 0
        while offset < data.count {
            let end = min(offset + step, data.count)
            let slice = data.subdata(in: offset..<end)
            chunks.append((offset: UInt64(offset), base64: slice.base64EncodedString()))
            offset = end
        }
        return MxrDraftAttachmentChunkPlan(
            resourceID: resourceID,
            sha256Hex: sha256Hex,
            totalBytes: UInt64(data.count),
            chunks: chunks
        )
    }

    public func uploadComposeAttachment(
        draftPath: String,
        accountID: String,
        draftID: String,
        filename: String,
        mimeType: String,
        data: Data
    ) async throws -> MxrUploadedAttachment {
        guard data.count <= Self.maxAttachmentBytes else {
            throw MxrAPIError.serverError(
                status: 413,
                code: "attachment_too_large",
                message: "Attachments must be 25 MB or smaller."
            )
        }
        let plan = Self.buildAttachmentChunkPlan(data: data)
        struct AttachmentMeta: Encodable {
            let id: String
            let draft_id: String
            let account_id: String
            let filename: String
            let mime_type: String
            let length_bytes: UInt64
            let sha256: String
        }
        struct BeginBody: Encodable {
            let draft_path: String
            let account_id: String
            let operation: String
            let metadata: AttachmentMeta
        }
        struct BeginResp: Decodable {
            let draft_id: String
            let revision: Int64
        }
        let declared: BeginResp = try await post(
            "/api/v1/mail/compose/session/attachment",
            body: BeginBody(
                draft_path: draftPath,
                account_id: accountID,
                operation: "begin",
                metadata: AttachmentMeta(
                    id: plan.resourceID,
                    draft_id: draftID,
                    account_id: accountID,
                    filename: filename,
                    mime_type: mimeType.isEmpty ? "application/octet-stream" : mimeType,
                    length_bytes: plan.totalBytes,
                    sha256: plan.sha256Hex
                )
            ),
            requireWorkspace: true
        )

        struct ChunkBody: Encodable {
            let draft_path: String
            let account_id: String
            let operation: String
            let resource_id: String
            let offset: UInt64
            let content_base64: String
        }
        struct ChunkResp: Decodable { let ok: Bool }
        for chunk in plan.chunks {
            let _: ChunkResp = try await post(
                "/api/v1/mail/compose/session/attachment",
                body: ChunkBody(
                    draft_path: draftPath,
                    account_id: accountID,
                    operation: "chunk",
                    resource_id: plan.resourceID,
                    offset: chunk.offset,
                    content_base64: chunk.base64
                ),
                requireWorkspace: true
            )
        }

        struct FinalizeBody: Encodable {
            let draft_path: String
            let account_id: String
            let operation: String
            let resource_id: String
            let expected_revision: Int64
        }
        return try await post(
            "/api/v1/mail/compose/session/attachment",
            body: FinalizeBody(
                draft_path: draftPath,
                account_id: accountID,
                operation: "finalize",
                resource_id: plan.resourceID,
                expected_revision: declared.revision
            ),
            requireWorkspace: true
        )
    }

    public func safetyCheckCompose(draftPath: String, accountID: String, expectedRevision: Int64?) async throws -> MxrSafetyReport {
        struct Body: Encodable {
            let draft_path: String
            let account_id: String
            let expected_revision: Int64?
        }
        let env: MxrSafetyCheckEnvelope = try await post(
            "/api/v1/mail/compose/session/safety-check",
            body: Body(draft_path: draftPath, account_id: accountID, expected_revision: expectedRevision),
            requireWorkspace: true
        )
        return env.report
    }

    public func sendComposeSession(
        draftPath: String,
        accountID: String,
        expectedRevision: Int64?,
        operationID: String,
        overrideSafetyToken: String? = nil
    ) async throws -> MxrComposeSendResponse {
        struct Body: Encodable {
            let draft_path: String
            let account_id: String
            let expected_revision: Int64?
            let operation_id: String
            let override_safety_token: String?
        }
        return try await post(
            "/api/v1/mail/compose/session/send",
            body: Body(
                draft_path: draftPath,
                account_id: accountID,
                expected_revision: expectedRevision,
                operation_id: operationID,
                override_safety_token: overrideSafetyToken
            ),
            requireWorkspace: true
        )
    }

    public func scheduleSend(
        draftID: String,
        sendAt: Date,
        expectedRevision: Int64?,
        undoWindow: Bool,
        managedAttachmentsReviewed: Bool = true
    ) async throws {
        struct Body: Encodable {
            let draft_id: String
            let send_at: Date
            let expected_revision: Int64?
            let undo_window: Bool
            let managed_attachments_reviewed: Bool
        }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post(
            "/api/v1/mail/scheduled-sends",
            body: Body(
                draft_id: draftID,
                send_at: sendAt,
                expected_revision: expectedRevision,
                undo_window: undoWindow,
                managed_attachments_reviewed: managedAttachmentsReviewed
            )
        )
    }

    public func cancelScheduledSend(draftID: String, undoWindow: Bool) async throws {
        try await delete(segments: ["api", "v1", "mail", "scheduled-sends", draftID], query: [URLQueryItem(name: "undo_window", value: undoWindow ? "true" : "false")])
    }

    public func discardComposeSession(draftPath: String, expectedRevision: Int64?) async {
        struct Body: Encodable { let draft_path: String; let expected_revision: Int64? }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp? = try? await post(
            "/api/v1/mail/compose/session/discard",
            body: Body(draft_path: draftPath, expected_revision: expectedRevision),
            requireWorkspace: true
        )
    }

    public func search(
        query text: String,
        mode: String = "hybrid",
        scope: String = "threads",
        accountID: String? = nil,
        limit: Int = 30
    ) async throws -> MxrSearchPage {
        var query = [
            URLQueryItem(name: "q", value: text),
            URLQueryItem(name: "mode", value: mode),
            URLQueryItem(name: "scope", value: scope),
            URLQueryItem(name: "limit", value: String(limit))
        ]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        return try await get("/api/v1/mail/search", query: query)
    }

    public func fetchSavedSearches() async throws -> [MxrSavedSearch] {
        let env: MxrSavedSearchesEnvelope = try await get("/api/v1/platform/saved-searches")
        return env.searches
    }

    public func createSavedSearch(name: String, query: String, searchMode: String = "hybrid") async throws -> MxrSavedSearch? {
        struct Body: Encodable {
            let name: String
            let query: String
            let search_mode: String
        }
        let data = try await postRawData(
            "/api/v1/platform/saved-searches/create",
            body: Body(name: name, query: query, search_mode: searchMode)
        )
        return try? decoder.decode(MxrSavedSearch.self, from: data)
    }

    public func deleteSavedSearch(id: String) async throws {
        struct Body: Encodable { let id: String }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post("/api/v1/platform/saved-searches/delete", body: Body(id: id))
    }

    public struct MxrSemanticStatus: Decodable, Sendable, Equatable {
        public let enabled: Bool
        public let ready: Bool
        public let indexed_messages: UInt64
        public let total_messages: UInt64
        public let state: String?

        private struct ProfileRow: Decodable {
            let profile: String?
            let status: String?
            let progress_completed: UInt64?
            let progress_total: UInt64?
        }

        enum CodingKeys: String, CodingKey {
            case enabled, ready, indexed_messages, total_messages, state, active_profile, profiles
        }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            enabled = (try? c.decode(Bool.self, forKey: .enabled)) ?? false
            let activeProfile = try? c.decode(String.self, forKey: .active_profile)
            let profiles = (try? c.decode([ProfileRow].self, forKey: .profiles)) ?? []
            if let matched = profiles.first(where: { $0.profile == activeProfile }) ?? profiles.first {
                let statusText = matched.status
                state = statusText
                ready = statusText?.lowercased() == "ready"
                indexed_messages = matched.progress_completed ?? 0
                total_messages = matched.progress_total ?? 0
            } else {
                ready = (try? c.decode(Bool.self, forKey: .ready)) ?? false
                indexed_messages = (try? c.decode(UInt64.self, forKey: .indexed_messages)) ?? 0
                total_messages = (try? c.decode(UInt64.self, forKey: .total_messages)) ?? 0
                state = try? c.decode(String.self, forKey: .state)
            }
        }
    }

    public func fetchSemanticStatus() async throws -> MxrSemanticStatus {
        struct Env: Decodable { let status: MxrSemanticStatus }
        let env: Env = try await get("/api/v1/platform/semantic/status")
        return env.status
    }

    public func modifyLabels(messageIDs: [String], add: [String] = [], remove: [String] = []) async throws -> MxrMutationEnvelope {
        struct Body: Encodable {
            let message_ids: [String]
            let add: [String]
            let remove: [String]
        }
        return try await post(
            "/api/v1/mail/mutations/labels",
            body: Body(message_ids: messageIDs, add: add, remove: remove)
        )
    }

    @discardableResult
    public func registerPushDevice(
        deviceToken: String,
        bundleID: String,
        sandbox: Bool,
        preferences: MXNotificationPreferences? = nil
    ) async throws -> Bool {
        struct Body: Encodable {
            let device_token: String
            let bundle_id: String
            let sandbox: Bool
            let preferences: MXNotificationPreferences?
        }
        struct Resp: Decodable {
            let ok: Bool?
            let apns_configured: Bool?
        }
        let resp: Resp = try await post(
            "/api/v1/remote/push/register",
            body: Body(
                device_token: deviceToken,
                bundle_id: bundleID,
                sandbox: sandbox,
                preferences: preferences
            )
        )
        return resp.apns_configured ?? false
    }

    @discardableResult
    public func updatePushPreferences(
        deviceToken: String?,
        preferences: MXNotificationPreferences
    ) async throws -> MXNotificationPreferences {
        struct Body: Encodable {
            let device_token: String?
            let preferences: MXNotificationPreferences
        }
        struct Resp: Decodable {
            let ok: Bool?
            let preferences: MXNotificationPreferences?
        }
        let resp: Resp = try await post(
            "/api/v1/remote/push/preferences",
            body: Body(device_token: deviceToken, preferences: preferences)
        )
        return resp.preferences ?? preferences
    }

    public func unregisterPushDevice(deviceToken: String) async throws {
        try await delete(
            "/api/v1/remote/push/register",
            query: [URLQueryItem(name: "device_token", value: deviceToken)]
        )
    }

    public func autocompleteContacts(query text: String) async throws -> [MxrContactSuggestion] {
        struct Env: Decodable { let contacts: [MxrContactSuggestion]? }
        let env: Env = try await get("/api/v1/mail/contacts/autocomplete", query: [URLQueryItem(name: "q", value: text)])
        return env.contacts ?? []
    }

    public func fetchChanges(since cursor: String?) async throws -> MxrChangesResponse {
        var query: [URLQueryItem] = []
        if let cursor, !cursor.isEmpty { query.append(URLQueryItem(name: "since", value: cursor)) }
        return try await get("/api/v1/changes", query: query)
    }

    public func buildSSERequest(since cursor: String?) throws -> URLRequest {
        guard let creds = credentials else { throw MxrAPIError.unauthorized("Not signed in.") }
        let base = try Self.normalizeBaseURL(creds.serverURL)
        var components = URLComponents(url: base.appendingPathComponent("api/v1/events/stream"), resolvingAgainstBaseURL: false)
        if let cursor, !cursor.isEmpty {
            components?.queryItems = [URLQueryItem(name: "since", value: cursor)]
        }
        guard let url = components?.url else { throw MxrAPIError.invalidURL }
        var req = URLRequest(url: url)
        req.httpMethod = "GET"
        req.setValue("text/event-stream", forHTTPHeaderField: "Accept")
        req.setValue("Bearer \(creds.accessToken)", forHTTPHeaderField: "Authorization")
        if let cursor, !cursor.isEmpty {
            req.setValue(cursor, forHTTPHeaderField: "Last-Event-ID")
        }
        req.timeoutInterval = 90
        return req
    }

    public static func buildURL(base: URL, pathSegments: [String], query: [URLQueryItem] = []) throws -> URL {
        guard var components = URLComponents(url: base, resolvingAgainstBaseURL: false) else {
            throw MxrAPIError.invalidURL
        }
        var allowed = CharacterSet.urlPathAllowed
        allowed.remove(charactersIn: "/:")
        let encodedSegments = pathSegments.map { segment in
            segment.addingPercentEncoding(withAllowedCharacters: allowed) ?? segment
        }
        var prefix = components.percentEncodedPath
        while prefix.hasSuffix("/") {
            prefix.removeLast()
        }
        components.percentEncodedPath = prefix + "/" + encodedSegments.joined(separator: "/")
        if !query.isEmpty {
            components.queryItems = query
        }
        guard let url = components.url else {
            throw MxrAPIError.invalidURL
        }
        return url
    }

    func get<T: Decodable>(segments: [String], query: [URLQueryItem] = []) async throws -> T {
        guard let creds = credentials else { throw MxrAPIError.unauthorized("Not signed in.") }
        let base = try Self.normalizeBaseURL(creds.serverURL)
        let url = try Self.buildURL(base: base, pathSegments: segments, query: query)
        return try await performGET(url: url, base: base, creds: creds)
    }

    func get<T: Decodable>(_ path: String, query: [URLQueryItem] = []) async throws -> T {
        guard let creds = credentials else { throw MxrAPIError.unauthorized("Not signed in.") }
        let base = try Self.normalizeBaseURL(creds.serverURL)
        let cleanPath = path.hasPrefix("/") ? String(path.dropFirst()) : path
        var components = URLComponents(url: base.appendingPathComponent(cleanPath), resolvingAgainstBaseURL: false)
        if !query.isEmpty { components?.queryItems = query }
        guard let url = components?.url else { throw MxrAPIError.invalidURL }
        return try await performGET(url: url, base: base, creds: creds)
    }

    private func performGET<T: Decodable>(url: URL, base: URL, creds: MxrCredentials) async throws -> T {
        var req = URLRequest(url: url)
        req.httpMethod = "GET"
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        req.setValue("Bearer \(creds.accessToken)", forHTTPHeaderField: "Authorization")
        if let wsHeader = creds.workspaceHeaderJSON {
            req.setValue(wsHeader, forHTTPHeaderField: "x-mxr-workspace")
        }
        let (data, _) = try await performRaw(req, baseHost: base.host ?? creds.serverURL, captureWorkspace: true)
        return try decode(T.self, from: data)
    }

    func post<B: Encodable, T: Decodable>(_ path: String, body: B, query: [URLQueryItem] = [], requireWorkspace: Bool = false) async throws -> T {
        guard let creds = credentials else { throw MxrAPIError.unauthorized("Not signed in.") }
        let base = try Self.normalizeBaseURL(creds.serverURL)
        let cleanPath = path.hasPrefix("/") ? String(path.dropFirst()) : path
        var components = URLComponents(url: base.appendingPathComponent(cleanPath), resolvingAgainstBaseURL: false)
        if !query.isEmpty { components?.queryItems = query }
        guard let url = components?.url else { throw MxrAPIError.invalidURL }
        return try await performPOST(url: url, base: base, creds: creds, body: body, requireWorkspace: requireWorkspace)
    }

    func post<B: Encodable, T: Decodable>(segments: [String], body: B, query: [URLQueryItem] = [], requireWorkspace: Bool = false) async throws -> T {
        guard let creds = credentials else { throw MxrAPIError.unauthorized("Not signed in.") }
        let base = try Self.normalizeBaseURL(creds.serverURL)
        let url = try Self.buildURL(base: base, pathSegments: segments, query: query)
        return try await performPOST(url: url, base: base, creds: creds, body: body, requireWorkspace: requireWorkspace)
    }

    private func performPOST<B: Encodable, T: Decodable>(
        url: URL,
        base: URL,
        creds: MxrCredentials,
        body: B,
        requireWorkspace: Bool
    ) async throws -> T {
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        req.setValue("Bearer \(creds.accessToken)", forHTTPHeaderField: "Authorization")
        if let wsHeader = creds.workspaceHeaderJSON {
            req.setValue(wsHeader, forHTTPHeaderField: "x-mxr-workspace")
        } else if requireWorkspace {
            throw MxrAPIError.workspaceConflict("Workspace identity is missing. Refresh first.")
        }
        req.httpBody = try encoder.encode(body)
        let (data, _) = try await performRaw(req, baseHost: base.host ?? creds.serverURL, captureWorkspace: false)
        return try decode(T.self, from: data)
    }

    func postRawData<B: Encodable>(_ path: String, body: B, requireWorkspace: Bool = false) async throws -> Data {
        guard let creds = credentials else { throw MxrAPIError.unauthorized("Not signed in.") }
        let base = try Self.normalizeBaseURL(creds.serverURL)
        let cleanPath = path.hasPrefix("/") ? String(path.dropFirst()) : path
        var req = URLRequest(url: base.appendingPathComponent(cleanPath))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        req.setValue("Bearer \(creds.accessToken)", forHTTPHeaderField: "Authorization")
        if let wsHeader = creds.workspaceHeaderJSON {
            req.setValue(wsHeader, forHTTPHeaderField: "x-mxr-workspace")
        } else if requireWorkspace {
            throw MxrAPIError.workspaceConflict("Workspace identity is missing. Refresh first.")
        }
        req.httpBody = try encoder.encode(body)
        let (data, _) = try await performRaw(req, baseHost: base.host ?? creds.serverURL, captureWorkspace: false)
        return data
    }

    @discardableResult
    func delete(_ path: String, query: [URLQueryItem] = []) async throws -> Data {
        guard let creds = credentials else { throw MxrAPIError.unauthorized("Not signed in.") }
        let base = try Self.normalizeBaseURL(creds.serverURL)
        let cleanPath = path.hasPrefix("/") ? String(path.dropFirst()) : path
        var components = URLComponents(url: base.appendingPathComponent(cleanPath), resolvingAgainstBaseURL: false)
        if !query.isEmpty { components?.queryItems = query }
        guard let url = components?.url else { throw MxrAPIError.invalidURL }
        return try await performDELETE(url: url, base: base, creds: creds)
    }

    @discardableResult
    func delete(segments: [String], query: [URLQueryItem] = []) async throws -> Data {
        guard let creds = credentials else { throw MxrAPIError.unauthorized("Not signed in.") }
        let base = try Self.normalizeBaseURL(creds.serverURL)
        let url = try Self.buildURL(base: base, pathSegments: segments, query: query)
        return try await performDELETE(url: url, base: base, creds: creds)
    }

    private func performDELETE(url: URL, base: URL, creds: MxrCredentials) async throws -> Data {
        var req = URLRequest(url: url)
        req.httpMethod = "DELETE"
        req.setValue("Bearer \(creds.accessToken)", forHTTPHeaderField: "Authorization")
        if let wsHeader = creds.workspaceHeaderJSON {
            req.setValue(wsHeader, forHTTPHeaderField: "x-mxr-workspace")
        }
        let (data, _) = try await performRaw(req, baseHost: base.host ?? creds.serverURL, captureWorkspace: false)
        return data
    }

    private func performRaw(
        _ req: URLRequest,
        baseHost: String,
        captureWorkspace: Bool
    ) async throws -> (Data, HTTPURLResponse) {
        try checkBinding()
        var req = req
        req.setValue(String(Self.expectedProtocol), forHTTPHeaderField: Self.protocolHeader)
        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await session.data(for: req)
        } catch {
            throw MxrAPIError.unreachable(baseHost)
        }
        guard let http = response as? HTTPURLResponse else {
            throw MxrAPIError.unreachable(baseHost)
        }
        try checkBinding()
        if captureWorkspace, credentialSource == nil,
           let wsHeader = http.value(forHTTPHeaderField: "x-mxr-workspace"),
           let wsData = wsHeader.data(using: .utf8),
           let ws = try? decoder.decode(MxrWorkspaceIdentity.self, from: wsData),
           let current = credentials,
           current.workspaceID != ws.workspace_id || current.recoveryGeneration != ws.recovery_generation {
            let updated = current.updatingWorkspace(id: ws.workspace_id, generation: ws.recovery_generation)
            self.credentials = updated
            workspaceObserver?(updated)
        }
        if (200...299).contains(http.statusCode) {
            return (data, http)
        }
        let parsed = try? decoder.decode(MxrAPIErrorPayload.self, from: data)
        let message = parsed?.error ?? HTTPURLResponse.localizedString(forStatusCode: http.statusCode)
        switch http.statusCode {
        case 401:
            throw MxrAPIError.unauthorized(message)
        case 409:
            if parsed?.code == "workspace_conflict" || parsed?.code == "workspace_owner_required" {
                throw MxrAPIError.workspaceConflict(message)
            }
            throw MxrAPIError.serverError(status: 409, code: parsed?.code, message: message)
        case 426:
            throw MxrAPIError.protocolMismatch(serverVersion: 0, requiredMin: Self.minSupportedProtocol)
        case 403:
            if let permission = MxrPermissionRequired.parse(status: 403, data: data, decoder: decoder) {
                throw MxrAPIError.permissionRequired(permission)
            }
            throw MxrAPIError.serverError(status: 403, code: parsed?.code, message: message)
        default:
            throw MxrAPIError.serverError(status: http.statusCode, code: parsed?.code, message: message)
        }
    }

    private func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        do {
            return try decoder.decode(type, from: data)
        } catch {
            throw MxrAPIError.decodingFailed(error.localizedDescription)
        }
    }
}
