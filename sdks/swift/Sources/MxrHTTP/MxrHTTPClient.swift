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

    public func updateCredentials(_ newCredentials: MxrCredentials?) {
        let changed = credentials != newCredentials
        credentials = newCredentials
        if changed {
            credentialEpoch &+= 1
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

    public func checkHealth(serverURL: String) async throws -> MxrHealthResponse {
        let base = try MxrURLBuilder.normalizeBaseURL(serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, path: "/api/v1/health")
        let request = MxrHTTPRequest(
            method: .get,
            url: url,
            headers: ["Accept": "application/json"]
        )
        let response = try await sendRaw(request, captureWorkspace: false, allowRetry: true)
        let health = try decode(MxrHealthResponse.self, from: response.data)
        if !MxrProtocol.isServerVersionSupported(health.protocol_version) {
            throw MxrError.protocolMismatch(
                serverVersion: health.protocol_version,
                requiredMin: MxrProtocol.minSupportedVersion
            )
        }
        return health
    }

    public func fetchLocalDebugToken(serverURL: String) async throws -> String {
        let base = try MxrURLBuilder.normalizeBaseURL(serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, path: "/api/v1/auth/local-token")
        let request = MxrHTTPRequest(
            method: .get,
            url: url,
            headers: ["Accept": "application/json"]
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
        credentials = initial
        workspaceTracker.reset(to: nil)

        do {
            let ready: MxrRemoteReadyResponse = try await get("/api/v1/remote/ready")
            if !MxrProtocol.isServerVersionSupported(ready.protocol_version) {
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

    public func fetchAdminStatus() async throws -> MxrAdminStatusResponse {
        try await get("/api/v1/admin/status")
    }

    public func fetchArchiveWorkspace() async throws -> MxrWorkspaceIdentity {
        struct WorkspaceEnvelope: Decodable { let workspace: MxrWorkspaceIdentity }
        let env: WorkspaceEnvelope = try await get("/api/v1/mail/archive-operations/workspace")
        return env.workspace
    }

    public func fetchAccounts() async throws -> [MxrAccountSummary] {
        let env: MxrAccountsEnvelope = try await get("/api/v1/platform/accounts")
        return env.accounts
    }

    public func fetchChanges(since cursor: String? = nil) async throws -> MxrLiveChangesResponse {
        var query: [URLQueryItem] = []
        if let cursor, !cursor.isEmpty {
            query.append(URLQueryItem(name: "since", value: cursor))
        }
        return try await get("/api/v1/changes", query: query)
    }

    public func buildSSERequest(since cursor: String? = nil) throws -> URLRequest {
        try checkBinding()
        guard let creds = credentials else {
            throw MxrError.unauthorized(message: "Not signed in.")
        }
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        var query: [URLQueryItem] = []
        if let cursor, !cursor.isEmpty {
            query.append(URLQueryItem(name: "since", value: cursor))
        }
        let url = try MxrURLBuilder.buildURL(base: base, path: "/api/v1/events/stream", query: query)
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("text/event-stream", forHTTPHeaderField: "Accept")
        request.setValue("Bearer \(creds.accessToken)", forHTTPHeaderField: "Authorization")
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
        query: [URLQueryItem] = []
    ) async throws -> Data {
        let creds = try requireCredentials()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, pathSegments: segments, query: query)
        return try await performGETRaw(url: url, creds: creds)
    }

    public func getRawData(
        _ path: String,
        query: [URLQueryItem] = []
    ) async throws -> Data {
        let creds = try requireCredentials()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, path: path, query: query)
        return try await performGETRaw(url: url, creds: creds)
    }

    public func get<T: Decodable & Sendable>(
        segments: [String],
        query: [URLQueryItem] = []
    ) async throws -> T {
        let data = try await getRawData(segments: segments, query: query)
        return try decode(T.self, from: data)
    }

    public func get<T: Decodable & Sendable>(
        _ path: String,
        query: [URLQueryItem] = []
    ) async throws -> T {
        let data = try await getRawData(path, query: query)
        return try decode(T.self, from: data)
    }

    public func postRawBytes(
        _ path: String,
        body: Data,
        query: [URLQueryItem] = [],
        requireWorkspace: Bool = false
    ) async throws -> Data {
        let creds = try requireCredentials()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, path: path, query: query)
        return try await performPOSTRawBytes(url: url, creds: creds, encodedBody: body, requireWorkspace: requireWorkspace)
    }

    public func postRawBytes(
        segments: [String],
        body: Data,
        query: [URLQueryItem] = [],
        requireWorkspace: Bool = false
    ) async throws -> Data {
        let creds = try requireCredentials()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, pathSegments: segments, query: query)
        return try await performPOSTRawBytes(url: url, creds: creds, encodedBody: body, requireWorkspace: requireWorkspace)
    }

    public func post<B: Encodable & Sendable, T: Decodable & Sendable>(
        _ path: String,
        body: B,
        query: [URLQueryItem] = [],
        requireWorkspace: Bool = false
    ) async throws -> T {
        let encodedBody = try encodeBody(body)
        let data = try await postRawBytes(path, body: encodedBody, query: query, requireWorkspace: requireWorkspace)
        return try decode(T.self, from: data)
    }

    public func post<B: Encodable & Sendable, T: Decodable & Sendable>(
        segments: [String],
        body: B,
        query: [URLQueryItem] = [],
        requireWorkspace: Bool = false
    ) async throws -> T {
        let encodedBody = try encodeBody(body)
        let data = try await postRawBytes(segments: segments, body: encodedBody, query: query, requireWorkspace: requireWorkspace)
        return try decode(T.self, from: data)
    }

    public func postRawData<B: Encodable & Sendable>(
        _ path: String,
        body: B,
        query: [URLQueryItem] = [],
        requireWorkspace: Bool = false
    ) async throws -> Data {
        let encodedBody = try encodeBody(body)
        return try await postRawBytes(path, body: encodedBody, query: query, requireWorkspace: requireWorkspace)
    }

    @discardableResult
    public func delete(
        _ path: String,
        query: [URLQueryItem] = []
    ) async throws -> Data {
        let creds = try requireCredentials()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, path: path, query: query)
        return try await performDELETE(url: url, creds: creds)
    }

    @discardableResult
    public func delete(
        segments: [String],
        query: [URLQueryItem] = []
    ) async throws -> Data {
        let creds = try requireCredentials()
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(base: base, pathSegments: segments, query: query)
        return try await performDELETE(url: url, creds: creds)
    }

    public func sendRaw(
        _ request: MxrHTTPRequest,
        captureWorkspace: Bool = false,
        allowRetry: Bool? = nil
    ) async throws -> MxrHTTPResponse {
        try checkBinding()
        var prepared = request
        prepared.headers[MxrProtocol.protocolHeader] = String(MxrProtocol.currentVersion)
        let shouldRetry = (allowRetry ?? request.method.isSafeRead) && request.method.isSafeRead
        let maxAttempts = shouldRetry ? (configuration.maxReadRetries + 1) : 1
        let expectedWorkspace = credentials?.workspaceIdentity ?? workspaceTracker.current
        let startingEpoch = credentialEpoch

        var attempt = 0
        while true {
            attempt += 1
            if Task.isCancelled {
                throw MxrError.cancelled
            }
            try checkBinding()
            try checkEpochUnchanged(startingEpoch)
            let response: MxrHTTPResponse
            do {
                response = try await transport.send(prepared)
            } catch let error as MxrError {
                try checkBinding()
                try checkEpochUnchanged(startingEpoch)
                if shouldRetry && attempt < maxAttempts && error.isRetryableRead {
                    let delay = retryDelay(attempt: attempt, error: error)
                    try await sleepForRetry(seconds: delay)
                    continue
                }
                throw error
            } catch is CancellationError {
                throw MxrError.cancelled
            } catch {
                try checkBinding()
                try checkEpochUnchanged(startingEpoch)
                let host = prepared.url.host ?? prepared.url.absoluteString
                let wrapped = MxrError.unreachable(host: host, detail: error.localizedDescription)
                if shouldRetry && attempt < maxAttempts {
                    let delay = retryDelay(attempt: attempt, error: wrapped)
                    try await sleepForRetry(seconds: delay)
                    continue
                }
                throw wrapped
            }

            try checkBinding()
            try checkEpochUnchanged(startingEpoch)
            try handleWorkspaceHeader(
                response: response,
                captureWorkspace: captureWorkspace,
                expectedWorkspace: expectedWorkspace
            )
            if (200...299).contains(response.statusCode) {
                return response
            }
            let mappedError = mapHTTPError(response: response, expectedWorkspace: expectedWorkspace)
            let offline = response.headerValue(for: MxrProtocol.offlineHeader) == "1"
            if shouldRetry && attempt < maxAttempts && !offline && mappedError.isRetryableRead {
                let delay = retryDelay(attempt: attempt, error: mappedError)
                try await sleepForRetry(seconds: delay)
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
        try checkBinding()
        var prepared = request
        prepared.headers[MxrProtocol.protocolHeader] = String(MxrProtocol.currentVersion)
        return try await transport.send(prepared)
    }

    private func performGETRaw(url: URL, creds: MxrCredentials) async throws -> Data {
        var headers: [String: String] = [
            "Accept": "application/json",
            "Authorization": "Bearer \(creds.accessToken)"
        ]
        if let wsHeader = resolvedWorkspaceHeader(for: creds) {
            headers[MxrProtocol.workspaceHeader] = wsHeader
        }
        let request = MxrHTTPRequest(method: .get, url: url, headers: headers)
        let response = try await sendRaw(request, captureWorkspace: true, allowRetry: true)
        return response.data
    }

    private func performPOSTRawBytes(
        url: URL,
        creds: MxrCredentials,
        encodedBody: Data,
        requireWorkspace: Bool
    ) async throws -> Data {
        var headers: [String: String] = [
            "Content-Type": "application/json",
            "Accept": "application/json",
            "Authorization": "Bearer \(creds.accessToken)"
        ]
        if let wsHeader = resolvedWorkspaceHeader(for: creds) {
            headers[MxrProtocol.workspaceHeader] = wsHeader
        } else if requireWorkspace {
            throw MxrError.workspaceConflict(message: "Workspace identity is missing. Refresh first.")
        }
        let request = MxrHTTPRequest(method: .post, url: url, headers: headers, body: encodedBody)
        let response = try await sendRaw(request, captureWorkspace: false, allowRetry: false)
        return response.data
    }

    private func performDELETE(url: URL, creds: MxrCredentials) async throws -> Data {
        var headers: [String: String] = [
            "Authorization": "Bearer \(creds.accessToken)"
        ]
        if let wsHeader = resolvedWorkspaceHeader(for: creds) {
            headers[MxrProtocol.workspaceHeader] = wsHeader
        }
        let request = MxrHTTPRequest(method: .delete, url: url, headers: headers)
        let response = try await sendRaw(request, captureWorkspace: false, allowRetry: false)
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
