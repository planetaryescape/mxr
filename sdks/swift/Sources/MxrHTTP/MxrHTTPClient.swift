import Foundation
import MxrCore
import os

public actor MxrHTTPClient {
    private let credentialStorage: OSAllocatedUnfairLock<MxrCredentials?>
    private var credentials: MxrCredentials? {
        get { currentCredentials() }
        set { credentialStorage.withLock { $0 = newValue } }
    }
    private let credentialSource: MxrHTTPClient?
    private let transport: any MxrHTTPTransport
    public nonisolated let configuration: MxrHTTPConfiguration
    public nonisolated let workspaceTracker: MxrWorkspaceTracker
    public let decoder: JSONDecoder
    public let encoder: JSONEncoder
    private var credentialEpoch: UInt64 = 0
    private var localTokenRefreshID: UUID?
    private var localTokenRefreshTask: Task<String, Error>?
    var inlineETags: [String: String] = [:]
    private var workspaceObserver: (@Sendable (MxrCredentials) -> Void)?

    public init(
        credentials: MxrCredentials? = nil,
        configuration: MxrHTTPConfiguration = MxrHTTPConfiguration(),
        workspaceTracker: MxrWorkspaceTracker? = nil,
        transport: (any MxrHTTPTransport)? = nil
    ) {
        self.credentialStorage = OSAllocatedUnfairLock(initialState: credentials)
        self.credentialSource = nil
        self.configuration = configuration
        self.workspaceTracker = workspaceTracker ?? MxrWorkspaceTracker(initial: credentials?.workspaceIdentity)
        self.transport = transport ?? MxrURLSessionTransport(configuration: configuration)
        self.decoder = MxrJSON.makeDecoder()
        self.encoder = MxrJSON.makeEncoder()
    }

    public init(
        boundTo credentials: MxrCredentials,
        sharingTransportWith source: MxrHTTPClient
    ) {
        self.credentialStorage = OSAllocatedUnfairLock(initialState: credentials)
        self.credentialSource = source
        self.configuration = source.configuration
        self.workspaceTracker = MxrWorkspaceTracker(initial: credentials.workspaceIdentity)
        self.transport = source.transport
        self.decoder = MxrJSON.makeDecoder()
        self.encoder = MxrJSON.makeEncoder()
    }

    public func forWorkspace(_ workspace: MxrWorkspaceIdentity) throws -> MxrHTTPClient {
        let creds = try requireCredentials()
        var pinnedConfig = configuration
        pinnedConfig.enforceWorkspace = true
        let updatedCreds = creds.updatingWorkspace(
            id: workspace.workspace_id,
            generation: workspace.recovery_generation
        )
        return MxrHTTPClient(
            credentials: updatedCreds,
            configuration: pinnedConfig,
            workspaceTracker: MxrWorkspaceTracker(initial: workspace),
            transport: transport
        )
    }

    public func updateCredentials(_ newCredentials: MxrCredentials?) {
        let changed = credentials != newCredentials
        credentials = newCredentials
        if changed {
            credentialEpoch &+= 1
            localTokenRefreshID = nil
            localTokenRefreshTask?.cancel()
            localTokenRefreshTask = nil
        }
        if let workspace = newCredentials?.workspaceIdentity {
            workspaceTracker.reset(to: workspace)
        } else {
            workspaceTracker.reset(to: nil)
        }
    }

    public func observeWorkspaceChanges(_ observer: (@Sendable (MxrCredentials) -> Void)?) {
        workspaceObserver = observer
    }

    public nonisolated func currentCredentials() -> MxrCredentials? {
        credentialStorage.withLock { $0 }
    }

    public func checkHealth(
        serverURL: String,
        timeout: TimeInterval? = nil
    ) async throws -> MxrHealthResponse {
        let base = try MxrURLBuilder.normalizeBaseURL(serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, path: "/api/v1/health")
        let request = MxrHTTPRequest(
            method: .get,
            url: url,
            headers: ["Accept": "application/json"],
            timeout: timeout
        )
        let response = try await sendRaw(request, captureWorkspace: false, allowRetry: true)
        let health = try decode(MxrHealthResponse.self, from: response.data)
        guard MxrProtocol.isCompatible(
            remoteCurrent: health.protocol_version,
            remoteMin: health.min_protocol_version
        ) else {
            throw MxrError.protocolMismatch(
                serverVersion: health.protocol_version,
                requiredMin: MxrProtocol.minSupportedVersion
            )
        }
        return health
    }

    public func fetchLocalDebugToken(
        serverURL: String,
        timeout: TimeInterval? = nil
    ) async throws -> String {
        let base = try MxrURLBuilder.normalizeBaseURL(serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, path: "/api/v1/auth/local-token")
        let request = MxrHTTPRequest(
            method: .get,
            url: url,
            headers: ["Accept": "application/json"],
            timeout: timeout
        )
        let response = try await sendRaw(request, captureWorkspace: false, allowRetry: true)
        struct LocalTokenPayload: Decodable { let token: String }
        return try decode(LocalTokenPayload.self, from: response.data).token
    }

    public func authenticate(
        serverURL: String,
        accessToken: String,
        deviceName: String
    ) async throws -> MxrCredentials {
        let base = try MxrURLBuilder.normalizeBaseURL(serverURL)
        let cleanToken = accessToken.trimmingCharacters(in: .whitespacesAndNewlines)
        let candidateClientID = cleanToken.contains(":")
            ? String(cleanToken.split(separator: ":", maxSplits: 1)[0])
            : nil
        let initial = MxrCredentials(
            serverURL: base.absoluteString,
            accessToken: cleanToken,
            deviceName: deviceName,
            clientID: candidateClientID
        )
        credentialEpoch &+= 1
        localTokenRefreshID = nil
        localTokenRefreshTask?.cancel()
        localTokenRefreshTask = nil
        credentials = initial
        workspaceTracker.reset(to: nil)

        do {
            let ready: MxrRemoteReadyResponse = try await get("/api/v1/remote/ready")
            if !MxrProtocol.isCompatible(
                remoteCurrent: ready.protocol_version,
                remoteMin: ready.min_protocol_version
            ) {
                throw MxrError.protocolMismatch(
                    serverVersion: ready.protocol_version,
                    requiredMin: MxrProtocol.minSupportedVersion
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
                    ? MxrRemoteCapability.mailOrder
                    : ready.capabilities,
                isSampleMode: false
            )
            credentials = updated
            workspaceTracker.reset(to: ready.workspace)
            return updated
        } catch let error as MxrError {
            if case .server(let status, _, _, _) = error, status == 404 {
                let statusResp: MxrAdminStatusResponse = try await get("/api/v1/admin/status")
                if let pv = statusResp.protocol_version, !MxrProtocol.isServerVersionSupported(pv) {
                    throw MxrError.protocolMismatch(
                        serverVersion: pv,
                        requiredMin: MxrProtocol.minSupportedVersion
                    )
                }
                var workspace = credentials?.workspaceIdentity ?? workspaceTracker.current
                if workspace == nil {
                    workspace = try? await fetchArchiveWorkspace()
                }
                let updated = MxrCredentials(
                    serverURL: base.absoluteString,
                    accessToken: cleanToken,
                    deviceName: deviceName,
                    clientID: candidateClientID,
                    workspaceID: workspace?.workspace_id,
                    recoveryGeneration: workspace?.recovery_generation,
                    capabilities: MxrRemoteCapability.mailOrder,
                    isSampleMode: false
                )
                credentials = updated
                if let workspace {
                    workspaceTracker.reset(to: workspace)
                }
                return updated
            }
            throw error
        }
    }

    public func fetchRemoteReady() async throws -> MxrRemoteReadyResponse {
        try await get("/api/v1/remote/ready")
    }

    public func fetchAdminStatus(timeout: TimeInterval? = nil) async throws -> MxrAdminStatusResponse {
        try await get("/api/v1/admin/status", timeout: timeout)
    }

    public func fetchArchiveWorkspace(timeout: TimeInterval? = nil) async throws -> MxrWorkspaceIdentity {
        struct WorkspaceEnvelope: Decodable, Sendable { let workspace: MxrWorkspaceIdentity }
        let env: WorkspaceEnvelope = try await get("/api/v1/mail/archive-operations/workspace", timeout: timeout)
        return env.workspace
    }

    public func fetchAccounts(timeout: TimeInterval? = nil) async throws -> [MxrAccountSummary] {
        let env: MxrAccountsEnvelope = try await get("/api/v1/platform/accounts", timeout: timeout)
        return env.accounts
    }

    public func fetchCalendarEvents(
        accountID: String? = nil,
        limit: Int = 200,
        sinceUTC: Int64? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> [MxrCalendarEvent] {
        var query = [URLQueryItem(name: "limit", value: String(limit))]
        if let accountID, !accountID.isEmpty {
            query.append(URLQueryItem(name: "account", value: accountID))
        }
        if let sinceUTC {
            query.append(URLQueryItem(name: "since_utc", value: String(sinceUTC)))
        }
        let env: MxrCalendarEventsResponse = try await get("/api/v1/mail/events", query: query, timeout: timeout)
        return env.events
    }

    public func exportCalendarIcs(
        messageID: String,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalendarIcsResponse {
        try await get(segments: ["api", "v1", "mail", "events", messageID, "ics"], timeout: timeout)
    }

    public func fetchCalDavStatus(
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalDavStatus {
        let env: MxrCalDavStatusResponse = try await get("/api/v1/mail/caldav", timeout: timeout)
        return env.status
    }

    public func listCalDavEvents(
        startUTC: Int64? = nil,
        endUTC: Int64? = nil,
        limit: Int = 200,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalDavEventsResponse {
        var query: [URLQueryItem] = [URLQueryItem(name: "limit", value: String(limit))]
        if let startUTC {
            query.append(URLQueryItem(name: "start_utc", value: String(startUTC)))
        }
        if let endUTC {
            query.append(URLQueryItem(name: "end_utc", value: String(endUTC)))
        }
        return try await get("/api/v1/mail/caldav/events", query: query, timeout: timeout)
    }

    public func setCalDavConnection(
        _ connection: MxrCalDavConnection?,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalDavStatus {
        struct Body: Encodable, Sendable {
            let connection: MxrCalDavConnection?
        }
        let env: MxrCalDavStatusResponse = try await post(
            "/api/v1/mail/caldav",
            body: Body(connection: connection),
            timeout: timeout
        )
        return env.status
    }

    public func pushCalendarEventToCalDav(
        messageID: String,
        dryRun: Bool = false,
        force: Bool = false,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalDavWriteResult {
        struct Body: Encodable, Sendable {
            let dry_run: Bool
            let force: Bool
        }
        let env: MxrCalDavWriteResponse = try await post(
            segments: ["api", "v1", "mail", "events", messageID, "caldav", "push"],
            body: Body(dry_run: dryRun, force: force),
            timeout: timeout
        )
        return env.result
    }

    public func deleteCalendarEventFromCalDav(
        messageID: String,
        dryRun: Bool = false,
        force: Bool = false,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalDavWriteResult {
        struct Body: Encodable, Sendable {
            let dry_run: Bool
            let force: Bool
        }
        let env: MxrCalDavWriteResponse = try await post(
            segments: ["api", "v1", "mail", "events", messageID, "caldav", "delete"],
            body: Body(dry_run: dryRun, force: force),
            timeout: timeout
        )
        return env.result
    }

    public func fetchChanges(since cursor: String? = nil, timeout: TimeInterval? = nil) async throws -> MxrLiveChangesResponse {
        var query: [URLQueryItem] = []
        if let cursor, !cursor.isEmpty {
            query.append(URLQueryItem(name: "since", value: cursor))
        }
        return try await get("/api/v1/changes", query: query, timeout: timeout)
    }

    func refreshLocalTokenForSSE(
        failingAuthorizationHeader: String?,
        timeout: TimeInterval
    ) async throws -> Bool {
        guard configuration.autoLocalToken else { return false }
        try checkSelectionCurrent()
        try checkBinding()
        let failingToken = bearerToken(from: failingAuthorizationHeader)
        _ = try await refreshLocalToken(failingToken: failingToken, timeout: timeout)
        return true
    }

    public func buildSSERequest(since cursor: String? = nil) async throws -> URLRequest {
        try checkSelectionCurrent()
        try checkBinding()
        let creds = try await ensureAccessTokenIfNeeded()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        var query: [URLQueryItem] = []
        if let cursor, !cursor.isEmpty {
            query.append(URLQueryItem(name: "since", value: cursor))
        }
        let url = try MxrURLBuilder.buildURL(base: base, path: "/api/v1/events/stream", query: query)
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("text/event-stream", forHTTPHeaderField: "Accept")
        if !creds.accessToken.isEmpty {
            request.setValue("Bearer \(creds.accessToken)", forHTTPHeaderField: "Authorization")
        }
        request.setValue(String(MxrProtocol.currentVersion), forHTTPHeaderField: MxrProtocol.protocolHeader)
        if configuration.enforceWorkspace, let wsHeader = resolvedWorkspaceHeader(for: creds) {
            request.setValue(wsHeader, forHTTPHeaderField: MxrProtocol.workspaceHeader)
        }
        if let cursor, !cursor.isEmpty {
            request.setValue(cursor, forHTTPHeaderField: "Last-Event-ID")
        }
        request.timeoutInterval = 90
        return request
    }

    public func getRawData(
        segments: [String],
        query: [URLQueryItem] = [],
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil,
        allowRetry: Bool? = nil
    ) async throws -> Data {
        let creds = try await ensureAccessTokenIfNeeded()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, pathSegments: segments, query: query)
        return try await performGETRaw(
            url: url,
            creds: creds,
            timeout: timeout,
            workspaceOverride: workspaceOverride,
            allowRetry: allowRetry
        )
    }

    public func getRawData(
        _ path: String,
        query: [URLQueryItem] = [],
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil,
        allowRetry: Bool? = nil
    ) async throws -> Data {
        let creds = try await ensureAccessTokenIfNeeded()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, path: path, query: query)
        return try await performGETRaw(
            url: url,
            creds: creds,
            timeout: timeout,
            workspaceOverride: workspaceOverride,
            allowRetry: allowRetry
        )
    }

    public func get<T: Decodable & Sendable>(
        segments: [String],
        query: [URLQueryItem] = [],
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil,
        allowRetry: Bool? = nil
    ) async throws -> T {
        let data = try await getRawData(
            segments: segments,
            query: query,
            timeout: timeout,
            workspaceOverride: workspaceOverride,
            allowRetry: allowRetry
        )
        return try decode(T.self, from: data)
    }

    public func get<T: Decodable & Sendable>(
        _ path: String,
        query: [URLQueryItem] = [],
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil,
        allowRetry: Bool? = nil
    ) async throws -> T {
        let data = try await getRawData(
            path,
            query: query,
            timeout: timeout,
            workspaceOverride: workspaceOverride,
            allowRetry: allowRetry
        )
        return try decode(T.self, from: data)
    }

    public func postRawBytes(
        _ path: String,
        body: Data,
        query: [URLQueryItem] = [],
        requireWorkspace: Bool = false,
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil
    ) async throws -> Data {
        let creds = try await ensureAccessTokenIfNeeded()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, path: path, query: query)
        return try await performPOSTRawBytes(
            url: url,
            creds: creds,
            encodedBody: body,
            requireWorkspace: requireWorkspace,
            timeout: timeout,
            workspaceOverride: workspaceOverride
        )
    }

    public func postRawBytes(
        segments: [String],
        body: Data,
        query: [URLQueryItem] = [],
        requireWorkspace: Bool = false,
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil
    ) async throws -> Data {
        let creds = try await ensureAccessTokenIfNeeded()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, pathSegments: segments, query: query)
        return try await performPOSTRawBytes(
            url: url,
            creds: creds,
            encodedBody: body,
            requireWorkspace: requireWorkspace,
            timeout: timeout,
            workspaceOverride: workspaceOverride
        )
    }

    public func post<B: Encodable & Sendable, T: Decodable & Sendable>(
        _ path: String,
        body: B,
        query: [URLQueryItem] = [],
        requireWorkspace: Bool = false,
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil
    ) async throws -> T {
        let encodedBody = try encodeBody(body)
        let data = try await postRawBytes(
            path,
            body: encodedBody,
            query: query,
            requireWorkspace: requireWorkspace,
            timeout: timeout,
            workspaceOverride: workspaceOverride
        )
        return try decode(T.self, from: data)
    }

    public func post<B: Encodable & Sendable, T: Decodable & Sendable>(
        segments: [String],
        body: B,
        query: [URLQueryItem] = [],
        requireWorkspace: Bool = false,
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil
    ) async throws -> T {
        let encodedBody = try encodeBody(body)
        let data = try await postRawBytes(
            segments: segments,
            body: encodedBody,
            query: query,
            requireWorkspace: requireWorkspace,
            timeout: timeout,
            workspaceOverride: workspaceOverride
        )
        return try decode(T.self, from: data)
    }

    public func postRawData<B: Encodable & Sendable>(
        _ path: String,
        body: B,
        query: [URLQueryItem] = [],
        requireWorkspace: Bool = false,
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil
    ) async throws -> Data {
        let encodedBody = try encodeBody(body)
        return try await postRawBytes(
            path,
            body: encodedBody,
            query: query,
            requireWorkspace: requireWorkspace,
            timeout: timeout,
            workspaceOverride: workspaceOverride
        )
    }

    @discardableResult
    public func delete(
        _ path: String,
        query: [URLQueryItem] = [],
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil
    ) async throws -> Data {
        let creds = try await ensureAccessTokenIfNeeded()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, path: path, query: query)
        return try await performDELETE(url: url, creds: creds, timeout: timeout, workspaceOverride: workspaceOverride)
    }

    @discardableResult
    public func delete(
        segments: [String],
        query: [URLQueryItem] = [],
        timeout: TimeInterval? = nil,
        workspaceOverride: MxrWorkspaceIdentity? = nil
    ) async throws -> Data {
        let creds = try await ensureAccessTokenIfNeeded()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, pathSegments: segments, query: query)
        return try await performDELETE(url: url, creds: creds, timeout: timeout, workspaceOverride: workspaceOverride)
    }

    public func sendRaw(
        _ request: MxrHTTPRequest,
        captureWorkspace: Bool = false,
        allowRetry: Bool? = nil,
        allowAuthRefresh: Bool = false
    ) async throws -> MxrHTTPResponse {
        try checkSelectionCurrent()
        try checkBinding()
        var prepared = request
        prepared.headers[MxrProtocol.protocolHeader] = String(MxrProtocol.currentVersion)
        let shouldRetry = (allowRetry ?? request.method.isSafeRead) && request.method.isSafeRead
        let maxAttempts = shouldRetry ? (configuration.maxReadRetries + 1) : 1
        let expectedWorkspace = parsedExpectedWorkspace(from: prepared) ?? credentials?.workspaceIdentity ?? workspaceTracker.current
        let startingEpoch = credentialEpoch
        let effectiveTimeout = prepared.timeout ?? configuration.requestTimeout
        let overallDeadline = prepared.timeout.map { Date().addingTimeInterval($0) }
        var refreshedAuth = false

        var attempt = 0
        while true {
            attempt += 1
            if Task.isCancelled {
                throw MxrError.cancelled
            }
            try checkSelectionCurrent()
            try checkBinding()
            try checkEpochUnchanged(startingEpoch)
            let attemptTimeout: TimeInterval
            if let overallDeadline {
                let remaining = overallDeadline.timeIntervalSinceNow
                if remaining <= 0 {
                    throw MxrError.timeout(seconds: effectiveTimeout)
                }
                attemptTimeout = remaining
            } else {
                attemptTimeout = effectiveTimeout
            }
            let response: MxrHTTPResponse
            do {
                response = try await sendWithTimeout(prepared, seconds: attemptTimeout)
            } catch let error as MxrError {
                try checkSelectionCurrent()
                try checkBinding()
                try checkEpochUnchanged(startingEpoch)
                if shouldRetry && attempt < maxAttempts && error.isRetryableRead {
                    let delay = retryDelay(attempt: attempt, error: error)
                    if let overallDeadline {
                        let remaining = overallDeadline.timeIntervalSinceNow
                        if remaining <= 0 {
                            throw MxrError.timeout(seconds: effectiveTimeout)
                        }
                        try await sleepForRetry(seconds: min(delay, remaining))
                        if overallDeadline.timeIntervalSinceNow <= 0 {
                            throw MxrError.timeout(seconds: effectiveTimeout)
                        }
                    } else {
                        try await sleepForRetry(seconds: delay)
                    }
                    continue
                }
                throw error
            } catch is CancellationError {
                throw MxrError.cancelled
            } catch {
                try checkSelectionCurrent()
                try checkBinding()
                try checkEpochUnchanged(startingEpoch)
                let host = prepared.url.host ?? prepared.url.absoluteString
                let wrapped = MxrError.unreachable(host: host, detail: error.localizedDescription)
                if shouldRetry && attempt < maxAttempts {
                    let delay = retryDelay(attempt: attempt, error: wrapped)
                    if let overallDeadline {
                        let remaining = overallDeadline.timeIntervalSinceNow
                        if remaining <= 0 {
                            throw MxrError.timeout(seconds: effectiveTimeout)
                        }
                        try await sleepForRetry(seconds: min(delay, remaining))
                        if overallDeadline.timeIntervalSinceNow <= 0 {
                            throw MxrError.timeout(seconds: effectiveTimeout)
                        }
                    } else {
                        try await sleepForRetry(seconds: delay)
                    }
                    continue
                }
                throw wrapped
            }

            try checkSelectionCurrent()
            try checkBinding()
            try checkEpochUnchanged(startingEpoch)
            if response.statusCode == 401,
               allowAuthRefresh,
               configuration.autoLocalToken,
               !refreshedAuth {
                refreshedAuth = true
                let refreshTimeout: TimeInterval
                if let overallDeadline {
                    let remaining = overallDeadline.timeIntervalSinceNow
                    if remaining <= 0 {
                        throw MxrError.timeout(seconds: effectiveTimeout)
                    }
                    refreshTimeout = remaining
                } else {
                    refreshTimeout = effectiveTimeout
                }
                let usedToken = bearerToken(from: prepared.headers["Authorization"])
                let freshToken = try await refreshLocalToken(failingToken: usedToken, timeout: refreshTimeout)
                prepared.headers["Authorization"] = "Bearer \(freshToken)"
                attempt -= 1
                continue
            }
            try handleWorkspaceHeader(
                response: response,
                captureWorkspace: captureWorkspace,
                expectedWorkspace: expectedWorkspace
            )
            if (200...299).contains(response.statusCode) {
                if let overallDeadline, overallDeadline.timeIntervalSinceNow <= 0 {
                    throw MxrError.timeout(seconds: effectiveTimeout)
                }
                return response
            }
            let mappedError = mapHTTPError(response: response, expectedWorkspace: expectedWorkspace)
            let offline = response.headerValue(for: MxrProtocol.offlineHeader) == "1"
            if shouldRetry && attempt < maxAttempts && !offline && mappedError.isRetryableRead {
                let delay = retryDelay(attempt: attempt, error: mappedError)
                if let overallDeadline {
                    let remaining = overallDeadline.timeIntervalSinceNow
                    if remaining <= 0 {
                        throw MxrError.timeout(seconds: effectiveTimeout)
                    }
                    try await sleepForRetry(seconds: min(delay, remaining))
                    if overallDeadline.timeIntervalSinceNow <= 0 {
                        throw MxrError.timeout(seconds: effectiveTimeout)
                    }
                } else {
                    try await sleepForRetry(seconds: delay)
                }
                continue
            }
            throw mappedError
        }
    }

    public func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        do {
            return try decoder.decode(type, from: data)
        } catch {
            throw MxrError.decoding(message: error.localizedDescription)
        }
    }

    func requireCredentials() throws -> MxrCredentials {
        try checkSelectionCurrent()
        try checkBinding()
        guard let creds = credentials else {
            throw MxrError.unauthorized(message: "Not signed in.")
        }
        return creds
    }

    func sendUnauthenticatedBestEffort(_ request: MxrHTTPRequest) async {
        var prepared = request
        prepared.headers[MxrProtocol.protocolHeader] = String(MxrProtocol.currentVersion)
        _ = try? await transport.send(prepared)
    }

    func sendDirectTransport(_ request: MxrHTTPRequest) async throws -> MxrHTTPResponse {
        try checkSelectionCurrent()
        try checkBinding()
        var prepared = request
        prepared.headers[MxrProtocol.protocolHeader] = String(MxrProtocol.currentVersion)
        let effectiveTimeout = prepared.timeout ?? configuration.requestTimeout
        return try await sendWithTimeout(prepared, seconds: effectiveTimeout)
    }

    private func ensureAccessTokenIfNeeded() async throws -> MxrCredentials {
        let creds = try requireCredentials()
        if !creds.accessToken.isEmpty || !configuration.autoLocalToken {
            return creds
        }
        let freshToken = try await refreshLocalToken(failingToken: "", timeout: configuration.requestTimeout)
        return MxrCredentials(
            serverURL: creds.serverURL,
            accessToken: freshToken,
            deviceName: creds.deviceName,
            clientID: creds.clientID,
            cleanupSecret: creds.cleanupSecret,
            workspaceID: creds.workspaceID,
            recoveryGeneration: creds.recoveryGeneration,
            capabilities: creds.capabilities,
            isSampleMode: creds.isSampleMode
        )
    }

    private func refreshLocalToken(failingToken: String?, timeout: TimeInterval) async throws -> String {
        let creds = try requireCredentials()
        let startingEpoch = credentialEpoch
        if let failingToken,
           !creds.accessToken.isEmpty,
           creds.accessToken != failingToken {
            return creds.accessToken
        }
        if let existingTask = localTokenRefreshTask {
            let token = try await existingTask.value
            try checkEpochUnchanged(startingEpoch)
            return token
        }
        let refreshID = UUID()
        let serverURL = creds.serverURL
        let transport = self.transport
        let decoder = self.decoder
        let task = Task<String, Error> {
            let base = try MxrURLBuilder.normalizeBaseURL(serverURL)
            let url = try MxrURLBuilder.buildURL(base: base, path: "/api/v1/auth/local-token")
            let request = MxrHTTPRequest(
                method: .get,
                url: url,
                headers: [
                    "Accept": "application/json",
                    MxrProtocol.protocolHeader: String(MxrProtocol.currentVersion)
                ],
                timeout: timeout
            )
            let response = try await Self.dispatchWithTimeout(
                transport: transport,
                request: request,
                seconds: timeout
            )
            guard (200...299).contains(response.statusCode) else {
                throw MxrError.unauthorized(message: "Could not refresh local bridge token.")
            }
            struct LocalTokenPayload: Decodable { let token: String }
            let payload: LocalTokenPayload
            do {
                payload = try decoder.decode(LocalTokenPayload.self, from: response.data)
            } catch {
                throw MxrError.decoding(message: "Invalid local token response: \(error.localizedDescription)")
            }
            guard !payload.token.isEmpty else {
                throw MxrError.unauthorized(message: "Local bridge returned an empty token.")
            }
            return payload.token
        }
        localTokenRefreshID = refreshID
        localTokenRefreshTask = task
        do {
            let freshToken = try await task.value
            if localTokenRefreshID == refreshID {
                localTokenRefreshID = nil
                localTokenRefreshTask = nil
            }
            try checkEpochUnchanged(startingEpoch)
            if let current = credentials, current.serverURL == serverURL {
                credentials = MxrCredentials(
                    serverURL: current.serverURL,
                    accessToken: freshToken,
                    deviceName: current.deviceName,
                    clientID: current.clientID,
                    cleanupSecret: current.cleanupSecret,
                    workspaceID: current.workspaceID,
                    recoveryGeneration: current.recoveryGeneration,
                    capabilities: current.capabilities,
                    isSampleMode: current.isSampleMode
                )
            }
            return freshToken
        } catch {
            if localTokenRefreshID == refreshID {
                localTokenRefreshID = nil
                localTokenRefreshTask = nil
            }
            throw error
        }
    }

    private func sendWithTimeout(
        _ request: MxrHTTPRequest,
        seconds: TimeInterval
    ) async throws -> MxrHTTPResponse {
        try await Self.dispatchWithTimeout(transport: transport, request: request, seconds: seconds)
    }

    private static func dispatchWithTimeout(
        transport: any MxrHTTPTransport,
        request: MxrHTTPRequest,
        seconds: TimeInterval
    ) async throws -> MxrHTTPResponse {
        guard seconds > 0 && seconds.isFinite else {
            return try await transport.send(request)
        }
        let settled = OSAllocatedUnfairLock(initialState: false)
        let tasks = OSAllocatedUnfairLock<(Task<Void, Never>?, Task<Void, Never>?)>(initialState: (nil, nil))
        let continuationHolder = OSAllocatedUnfairLock<CheckedContinuation<MxrHTTPResponse, Error>?>(initialState: nil)

        @Sendable func finish(with result: Result<MxrHTTPResponse, Error>) {
            let shouldResume = settled.withLock { already -> Bool in
                if already { return false }
                already = true
                return true
            }
            guard shouldResume else { return }
            let pair = tasks.withLock { current -> (Task<Void, Never>?, Task<Void, Never>?) in
                let copy = current
                current = (nil, nil)
                return copy
            }
            pair.0?.cancel()
            pair.1?.cancel()
            let continuation = continuationHolder.withLock { current -> CheckedContinuation<MxrHTTPResponse, Error>? in
                let copy = current
                current = nil
                return copy
            }
            continuation?.resume(with: result)
        }

        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                continuationHolder.withLock { $0 = continuation }
                if Task.isCancelled {
                    finish(with: .failure(MxrError.cancelled))
                    return
                }
                let sendTask = Task {
                    do {
                        let response = try await transport.send(request)
                        finish(with: .success(response))
                    } catch is CancellationError {
                        finish(with: .failure(MxrError.cancelled))
                    } catch {
                        finish(with: .failure(error))
                    }
                }
                let timerTask = Task {
                    do {
                        try await Task.sleep(for: .seconds(seconds))
                        finish(with: .failure(MxrError.timeout(seconds: seconds)))
                    } catch {
                        finish(with: .failure(MxrError.cancelled))
                    }
                }
                let alreadySettled = settled.withLock { $0 }
                if alreadySettled {
                    sendTask.cancel()
                    timerTask.cancel()
                } else {
                    tasks.withLock { $0 = (sendTask, timerTask) }
                }
            }
        } onCancel: {
            finish(with: .failure(MxrError.cancelled))
        }
    }

    private func performGETRaw(
        url: URL,
        creds: MxrCredentials,
        timeout: TimeInterval?,
        workspaceOverride: MxrWorkspaceIdentity?,
        allowRetry: Bool?
    ) async throws -> Data {
        var headers: [String: String] = [
            "Accept": "application/json"
        ]
        if !creds.accessToken.isEmpty {
            headers["Authorization"] = "Bearer \(creds.accessToken)"
        }
        if let wsHeader = workspaceOverride?.headerJSON ?? resolvedWorkspaceHeader(for: creds) {
            headers[MxrProtocol.workspaceHeader] = wsHeader
        }
        let request = MxrHTTPRequest(method: .get, url: url, headers: headers, timeout: timeout)
        let response = try await sendRaw(
            request,
            captureWorkspace: workspaceOverride == nil,
            allowRetry: allowRetry ?? true,
            allowAuthRefresh: true
        )
        return response.data
    }

    private func performPOSTRawBytes(
        url: URL,
        creds: MxrCredentials,
        encodedBody: Data,
        requireWorkspace: Bool,
        timeout: TimeInterval?,
        workspaceOverride: MxrWorkspaceIdentity?
    ) async throws -> Data {
        var headers: [String: String] = [
            "Content-Type": "application/json",
            "Accept": "application/json"
        ]
        if !creds.accessToken.isEmpty {
            headers["Authorization"] = "Bearer \(creds.accessToken)"
        }
        if let wsHeader = workspaceOverride?.headerJSON ?? resolvedWorkspaceHeader(for: creds) {
            headers[MxrProtocol.workspaceHeader] = wsHeader
        } else if requireWorkspace {
            throw MxrError.workspaceConflict(message: "Workspace identity is missing. Refresh first.")
        }
        let request = MxrHTTPRequest(
            method: .post,
            url: url,
            headers: headers,
            body: encodedBody,
            timeout: timeout
        )
        let response = try await sendRaw(
            request,
            captureWorkspace: false,
            allowRetry: false,
            allowAuthRefresh: true
        )
        return response.data
    }

    private func performDELETE(
        url: URL,
        creds: MxrCredentials,
        timeout: TimeInterval?,
        workspaceOverride: MxrWorkspaceIdentity?
    ) async throws -> Data {
        var headers: [String: String] = [:]
        if !creds.accessToken.isEmpty {
            headers["Authorization"] = "Bearer \(creds.accessToken)"
        }
        if let wsHeader = workspaceOverride?.headerJSON ?? resolvedWorkspaceHeader(for: creds) {
            headers[MxrProtocol.workspaceHeader] = wsHeader
        }
        let request = MxrHTTPRequest(method: .delete, url: url, headers: headers, timeout: timeout)
        let response = try await sendRaw(
            request,
            captureWorkspace: false,
            allowRetry: false,
            allowAuthRefresh: true
        )
        return response.data
    }

    private func encodeBody<B: Encodable>(_ body: B) throws -> Data {
        do {
            return try encoder.encode(body)
        } catch {
            throw MxrError.decoding(message: "Could not encode request body: \(error.localizedDescription)")
        }
    }

    private func resolvedWorkspaceHeader(for creds: MxrCredentials) -> String? {
        creds.workspaceHeaderJSON ?? workspaceTracker.current?.headerJSON
    }

    private func parsedExpectedWorkspace(from request: MxrHTTPRequest) -> MxrWorkspaceIdentity? {
        guard let raw = request.headers[MxrProtocol.workspaceHeader] else {
            return nil
        }
        return try? MxrWorkspaceIdentity.parseHeader(raw)
    }

    private func bearerToken(from header: String?) -> String? {
        guard let header else { return nil }
        if header.hasPrefix("Bearer ") {
            return String(header.dropFirst("Bearer ".count))
        }
        return header
    }

    private func checkSelectionCurrent() throws {
        guard let path = configuration.selectionStatePath,
              let expected = configuration.expectedSelectionState else {
            return
        }
        let isCurrent = try MxrProfilePaths.selectionIsCurrent(
            statePath: path,
            expectedGeneration: expected.generation,
            expectedState: expected
        )
        if !isCurrent {
            throw MxrError.selectionChanged(
                message: "Saved connection changed. Close and reopen this client."
            )
        }
    }

    private func checkEpochUnchanged(_ startingEpoch: UInt64) throws {
        guard credentialEpoch == startingEpoch else {
            throw MxrError.unauthorized(message: "The connected mailbox changed.")
        }
    }

    private func checkBinding() throws {
        guard let credentialSource else { return }
        guard let credentials,
              let active = credentialSource.currentCredentials(),
              active.cacheNamespace == credentials.cacheNamespace,
              active.accessToken == credentials.accessToken else {
            throw MxrError.unauthorized(message: "The connected mailbox changed.")
        }
    }

    private func handleWorkspaceHeader(
        response: MxrHTTPResponse,
        captureWorkspace: Bool,
        expectedWorkspace: MxrWorkspaceIdentity?
    ) throws {
        guard let rawHeader = response.headerValue(for: MxrProtocol.workspaceHeader) else {
            return
        }
        let parsed = try? MxrWorkspaceIdentity.parseHeader(rawHeader)
        guard let observed = parsed else {
            if configuration.enforceWorkspace {
                throw MxrError.decoding(message: "Malformed X-Mxr-Workspace header.")
            }
            return
        }
        if configuration.enforceWorkspace, let expectedWorkspace, expectedWorkspace != observed {
            throw MxrError.workspaceConflict(
                message: "The server workspace changed. Refresh to continue.",
                expected: expectedWorkspace,
                actual: observed
            )
        }
        guard captureWorkspace, credentialSource == nil else { return }
        workspaceTracker.observe(observed)
        if let current = credentials,
           current.workspaceID != observed.workspace_id || current.recoveryGeneration != observed.recovery_generation {
            let updated = current.updatingWorkspace(
                id: observed.workspace_id,
                generation: observed.recovery_generation
            )
            credentials = updated
            workspaceObserver?(updated)
        }
    }

    private func mapHTTPError(
        response: MxrHTTPResponse,
        expectedWorkspace: MxrWorkspaceIdentity?
    ) -> MxrError {
        let parsed = try? decoder.decode(MxrAPIErrorPayload.self, from: response.data)
        let message = parsed?.resolvedMessage
            ?? HTTPURLResponse.localizedString(forStatusCode: response.statusCode)
        let retryAfter = MxrRetryAfterParser.parseSeconds(response.headerValue(for: "retry-after"))
        let actualWorkspace = try? MxrWorkspaceIdentity.parseHeader(
            response.headerValue(for: MxrProtocol.workspaceHeader)
        )

        switch response.statusCode {
        case 401:
            return .unauthorized(message: message)
        case 409:
            if parsed?.code == "workspace_conflict" || parsed?.code == "workspace_owner_required" {
                return .workspaceConflict(
                    message: message,
                    expected: expectedWorkspace,
                    actual: actualWorkspace
                )
            }
            return .server(
                status: 409,
                code: parsed?.code,
                message: message,
                retryAfterSeconds: retryAfter
            )
        case 426:
            return .protocolMismatch(
                serverVersion: 0,
                requiredMin: MxrProtocol.minSupportedVersion,
                message: message
            )
        case 403:
            if let permission = MxrPermissionRequired.parse(
                status: 403,
                data: response.data,
                decoder: decoder
            ) {
                return .permissionRequired(permission)
            }
            return .server(
                status: 403,
                code: parsed?.code,
                message: message,
                retryAfterSeconds: retryAfter
            )
        default:
            return .server(
                status: response.statusCode,
                code: parsed?.code,
                message: message,
                retryAfterSeconds: retryAfter
            )
        }
    }

    private func retryDelay(attempt: Int, error: MxrError) -> Double {
        if case .server(_, _, _, let retryAfter?) = error {
            return min(configuration.maxRetryDelay, max(0, retryAfter))
        }
        let multiplier = pow(2.0, Double(max(0, attempt - 1)))
        return min(configuration.maxRetryDelay, configuration.retryBaseDelay * multiplier)
    }

    private func sleepForRetry(seconds: Double) async throws {
        guard seconds > 0 else { return }
        do {
            try await Task.sleep(for: .seconds(seconds))
        } catch is CancellationError {
            throw MxrError.cancelled
        }
    }
}
