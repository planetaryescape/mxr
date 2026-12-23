import Foundation
import MxrCore
import MxrHTTP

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

    public init(sdkError: MxrError) {
        switch sdkError {
        case .invalidURL:
            self = .invalidURL
        case .unauthorized(let message):
            self = .unauthorized(message)
        case .workspaceConflict(let message, _, _):
            self = .workspaceConflict(message)
        case .protocolMismatch(let serverVersion, let requiredMin, _):
            self = .protocolMismatch(serverVersion: serverVersion, requiredMin: requiredMin)
        case .server(let status, let code, let message, _):
            self = .serverError(status: status, code: code, message: message)
        case .unreachable(let host, _):
            self = .unreachable(host)
        case .transport(let message):
            self = .unreachable(message)
        case .timeout:
            self = .unreachable("server")
        case .cancelled:
            self = .unreachable("cancelled")
        case .decoding(let message):
            self = .decodingFailed(message)
        case .framing(let message):
            self = .decodingFailed(message)
        case .selectionChanged(let message):
            self = .workspaceConflict(message)
        case .daemon(_, let code, let message, _):
            self = .serverError(status: 500, code: code, message: message)
        case .pairingPending:
            self = .pairingPending
        case .pairingRejected:
            self = .pairingRejected
        case .pairingExpired:
            self = .pairingExpired
        case .permissionRequired(let permission):
            self = .permissionRequired(permission)
        }
    }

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

public actor MxrAPIClient {
    public static let minSupportedProtocol = MxrProtocol.minSupportedVersion
    public static let expectedProtocol = MxrProtocol.currentVersion
    public static let protocolHeader = MxrProtocol.protocolHeader

    public nonisolated let sdkClient: MxrHTTPClient
    private let decoder: JSONDecoder
    private let encoder: JSONEncoder

    public init(credentials: MxrCredentials? = nil, protocolClasses: [AnyClass]? = nil) {
        let config = MxrHTTPConfiguration(
            requestTimeout: 20,
            resourceTimeout: 60,
            maxReadRetries: protocolClasses == nil ? 2 : 0,
            protocolClasses: protocolClasses
        )
        self.sdkClient = MxrHTTPClient(credentials: credentials, configuration: config)
        self.decoder = MxrJSON.makeDecoder()
        self.encoder = MxrJSON.makeEncoder()
    }

    init(boundTo credentials: MxrCredentials, sharingTransportWith source: MxrAPIClient) {
        self.sdkClient = MxrHTTPClient(boundTo: credentials, sharingTransportWith: source.sdkClient)
        self.decoder = MxrJSON.makeDecoder()
        self.encoder = MxrJSON.makeEncoder()
    }

    public func updateCredentials(_ newCredentials: MxrCredentials?) async {
        await sdkClient.updateCredentials(newCredentials)
    }

    public func observeWorkspaceChanges(_ observer: (@Sendable (MxrCredentials) -> Void)?) async {
        await sdkClient.observeWorkspaceChanges(observer)
    }

    public nonisolated func currentCredentials() -> MxrCredentials? {
        sdkClient.currentCredentials()
    }

    public static func normalizeBaseURL(_ raw: String) throws -> URL {
        do {
            return try MxrURLBuilder.normalizeBaseURL(raw)
        } catch let error as MxrError {
            throw MxrAPIError(sdkError: error)
        }
    }

    public static func validateAccessKeyShape(_ raw: String) -> String? {
        MxrURLBuilder.validateAccessKeyShape(raw)
    }

    public func checkHealth(serverURL: String) async throws -> MxrHealthResponse {
        try await mapSDKError {
            try await sdkClient.checkHealth(serverURL: serverURL)
        }
    }

    public func fetchLocalDebugToken(serverURL: String) async throws -> String {
        try await mapSDKError {
            try await sdkClient.fetchLocalDebugToken(serverURL: serverURL)
        }
    }

    public func authenticate(serverURL: String, accessToken: String, deviceName: String) async throws -> MxrCredentials {
        try await mapSDKError {
            try await sdkClient.authenticate(serverURL: serverURL, accessToken: accessToken, deviceName: deviceName)
        }
    }

    public func startPairing(
        serverURL: String,
        deviceName: String,
        capabilities: [String],
        secrets: PairingDraftSecrets
    ) async throws -> MxrPendingPairing {
        try await mapSDKError {
            try await sdkClient.startPairing(
                serverURL: serverURL,
                deviceName: deviceName,
                capabilities: capabilities,
                secrets: secrets
            )
        }
    }

    public func claimPairing(
        serverURL: String,
        requestID: String,
        secrets: PairingDraftSecrets
    ) async throws -> MxrRegisteredClient {
        try await mapSDKError {
            try await sdkClient.claimPairing(serverURL: serverURL, requestID: requestID, secrets: secrets)
        }
    }

    public func abandonPairing(serverURL: String, requestID: String, cleanupSecret: String) async {
        await sdkClient.abandonPairing(serverURL: serverURL, requestID: requestID, cleanupSecret: cleanupSecret)
    }

    public func deregisterSelf() async {
        await sdkClient.deregisterSelf()
    }

    public func fetchAccounts() async throws -> [MxrAccountSummary] {
        try await mapSDKError {
            try await sdkClient.fetchAccounts()
        }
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
        try await mapSDKError {
            try await sdkClient.fetchInlineImage(messageID: messageID, source: source)
        }
    }

    public func downloadAttachment(messageID: String, attachmentID: String) async throws -> (Data, String, String) {
        try await mapSDKError {
            try await sdkClient.downloadAttachment(messageID: messageID, attachmentID: attachmentID)
        }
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

    public typealias MxrUploadedAttachment = MxrCore.MxrUploadedAttachment
    public typealias MxrDraftAttachmentChunkPlan = MxrCore.MxrDraftAttachmentChunkPlan

    public static let maxAttachmentBytes: Int = MxrProtocol.maxAttachmentBytes
    public static let attachmentChunkBytes: Int = MxrProtocol.defaultAttachmentChunkBytes

    public static func buildAttachmentChunkPlan(
        data: Data,
        resourceID: String = UUID().uuidString.lowercased(),
        chunkSize: Int = attachmentChunkBytes
    ) -> MxrDraftAttachmentChunkPlan {
        MxrAttachmentCodec.buildChunkPlan(data: data, resourceID: resourceID, chunkSize: chunkSize)
    }

    public func uploadComposeAttachment(
        draftPath: String,
        accountID: String,
        draftID: String,
        filename: String,
        mimeType: String,
        data: Data
    ) async throws -> MxrUploadedAttachment {
        try await mapSDKError {
            try await sdkClient.uploadComposeAttachment(
                draftPath: draftPath,
                accountID: accountID,
                draftID: draftID,
                filename: filename,
                mimeType: mimeType,
                data: data
            )
        }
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

    public func buildSSERequest(since cursor: String?) async throws -> URLRequest {
        try await mapSDKError {
            try await sdkClient.buildSSERequest(since: cursor)
        }
    }

    public static func buildURL(base: URL, pathSegments: [String], query: [URLQueryItem] = []) throws -> URL {
        do {
            return try MxrURLBuilder.buildURL(base: base, pathSegments: pathSegments, query: query)
        } catch let error as MxrError {
            throw MxrAPIError(sdkError: error)
        }
    }

    func get<T: Decodable>(segments: [String], query: [URLQueryItem] = []) async throws -> T {
        let data = try await mapSDKError {
            try await sdkClient.getRawData(segments: segments, query: query)
        }
        return try decode(T.self, from: data)
    }

    func get<T: Decodable>(_ path: String, query: [URLQueryItem] = []) async throws -> T {
        let data = try await mapSDKError {
            try await sdkClient.getRawData(path, query: query)
        }
        return try decode(T.self, from: data)
    }

    func post<B: Encodable, T: Decodable>(_ path: String, body: B, query: [URLQueryItem] = [], requireWorkspace: Bool = false) async throws -> T {
        let encoded = try encodeBody(body)
        let data = try await mapSDKError {
            try await sdkClient.postRawBytes(path, body: encoded, query: query, requireWorkspace: requireWorkspace)
        }
        return try decode(T.self, from: data)
    }

    func post<B: Encodable, T: Decodable>(segments: [String], body: B, query: [URLQueryItem] = [], requireWorkspace: Bool = false) async throws -> T {
        let encoded = try encodeBody(body)
        let data = try await mapSDKError {
            try await sdkClient.postRawBytes(segments: segments, body: encoded, query: query, requireWorkspace: requireWorkspace)
        }
        return try decode(T.self, from: data)
    }

    func postRawData<B: Encodable>(_ path: String, body: B, requireWorkspace: Bool = false) async throws -> Data {
        let encoded = try encodeBody(body)
        return try await mapSDKError {
            try await sdkClient.postRawBytes(path, body: encoded, requireWorkspace: requireWorkspace)
        }
    }

    private func encodeBody<B: Encodable>(_ body: B) throws -> Data {
        do {
            return try encoder.encode(body)
        } catch {
            throw MxrAPIError.decodingFailed(error.localizedDescription)
        }
    }

    private func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        do {
            return try decoder.decode(type, from: data)
        } catch {
            throw MxrAPIError.decodingFailed(error.localizedDescription)
        }
    }

    @discardableResult
    func delete(_ path: String, query: [URLQueryItem] = []) async throws -> Data {
        try await mapSDKError {
            try await sdkClient.delete(path, query: query)
        }
    }

    @discardableResult
    func delete(segments: [String], query: [URLQueryItem] = []) async throws -> Data {
        try await mapSDKError {
            try await sdkClient.delete(segments: segments, query: query)
        }
    }

    private func mapSDKError<T>(_ operation: () async throws -> T) async throws -> T {
        do {
            return try await operation()
        } catch let error as MxrError {
            throw MxrAPIError(sdkError: error)
        }
    }
}
