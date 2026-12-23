import Foundation
import MxrCore

public struct MxrIPCConfiguration: Sendable {
    public var clientKind: MxrClientKind
    public var protocolVersion: Int
    public var requestTimeout: TimeInterval
    public var handshakeTimeout: TimeInterval
    public var localReadsOnly: Bool
    public var enforceWorkspace: Bool

    public init(
        clientKind: MxrClientKind = .human,
        protocolVersion: Int = MxrProtocol.currentVersion,
        requestTimeout: TimeInterval = 30,
        handshakeTimeout: TimeInterval = 15,
        localReadsOnly: Bool = false,
        enforceWorkspace: Bool = false
    ) {
        self.clientKind = clientKind
        self.protocolVersion = protocolVersion
        self.requestTimeout = max(0.1, requestTimeout)
        self.handshakeTimeout = max(0.1, handshakeTimeout)
        self.localReadsOnly = localReadsOnly
        self.enforceWorkspace = enforceWorkspace
    }
}

public actor MxrIPCClient {
    public nonisolated let configuration: MxrIPCConfiguration
    public nonisolated let workspaceTracker: MxrWorkspaceTracker

    private let transport: any MxrIPCFrameTransport
    private let selectionStatePath: String?
    private let selectionGeneration: UInt64?
    private let decoder: JSONDecoder
    private let encoder: JSONEncoder

    private var nextID: UInt64 = 1
    private var pending: [UInt64: CheckedContinuation<MxrIPCResponseData, Error>] = [:]
    private var eventSubscribers: [UUID: AsyncStream<MxrStreamEvent>.Continuation] = [:]
    private var readerTask: Task<Void, Never>?
    private var closed = false
    private var reportedProtocolVersion: Int?

    private init(
        transport: any MxrIPCFrameTransport,
        configuration: MxrIPCConfiguration,
        workspaceTracker: MxrWorkspaceTracker,
        selectionStatePath: String?,
        selectionGeneration: UInt64?
    ) {
        self.transport = transport
        self.configuration = configuration
        self.workspaceTracker = workspaceTracker
        self.selectionStatePath = selectionStatePath
        self.selectionGeneration = selectionGeneration
        self.decoder = MxrJSON.makeDecoder()
        self.encoder = MxrJSON.makeEncoder()
    }

    public static func connect(
        configuration: MxrIPCConfiguration = MxrIPCConfiguration(),
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) async throws -> MxrIPCClient {
        let target = try MxrDaemonDiscovery.resolve(environment: environment)
        return try await connect(target: target, configuration: configuration)
    }

    public static func connect(
        target: MxrDaemonTarget,
        configuration: MxrIPCConfiguration = MxrIPCConfiguration(),
        workspaceTracker: MxrWorkspaceTracker? = nil
    ) async throws -> MxrIPCClient {
        try verifySelection(
            statePath: target.selectionStatePath,
            expectedGeneration: target.selectionGeneration
        )
        let transport: any MxrIPCFrameTransport
        let initialWorkspace: MxrWorkspaceIdentity?
        switch target {
        case .unixSocket(let path, _, _):
            transport = try await MxrUnixSocketTransport.connect(path: path)
            initialWorkspace = nil
        case .pairedRemote(let origin, let clientID, let secret, let expectedWorkspace, let allowInsecureLoopback, _, _):
            transport = try await MxrWSSIPCTransport.connect(
                origin: origin,
                clientID: clientID,
                secret: secret,
                allowInsecureLoopback: allowInsecureLoopback,
                timeout: configuration.handshakeTimeout
            )
            initialWorkspace = expectedWorkspace
        }

        return try await connect(
            transport: transport,
            configuration: configuration,
            workspaceTracker: workspaceTracker ?? MxrWorkspaceTracker(initial: initialWorkspace),
            selectionStatePath: target.selectionStatePath,
            selectionGeneration: target.selectionGeneration
        )
    }

    public static func connect(
        transport: any MxrIPCFrameTransport,
        configuration: MxrIPCConfiguration = MxrIPCConfiguration(),
        workspaceTracker: MxrWorkspaceTracker = MxrWorkspaceTracker(),
        selectionStatePath: String? = nil,
        selectionGeneration: UInt64? = nil
    ) async throws -> MxrIPCClient {
        try verifySelection(statePath: selectionStatePath, expectedGeneration: selectionGeneration)
        let client = MxrIPCClient(
            transport: transport,
            configuration: configuration,
            workspaceTracker: workspaceTracker,
            selectionStatePath: selectionStatePath,
            selectionGeneration: selectionGeneration
        )
        do {
            try await client.performHandshake()
            return client
        } catch {
            await client.close()
            throw error
        }
    }

    public var daemonProtocolVersion: Int? {
        reportedProtocolVersion
    }

    public func events() -> AsyncStream<MxrStreamEvent> {
        AsyncStream { continuation in
            let id = UUID()
            if closed {
                continuation.finish()
                return
            }
            eventSubscribers[id] = continuation
            continuation.onTermination = { [weak self] _ in
                Task { await self?.removeSubscriber(id) }
            }
        }
    }

    public func close() async {
        guard !closed else { return }
        closed = true
        readerTask?.cancel()
        readerTask = nil
        await transport.close()
        let waiting = pending
        pending.removeAll()
        for (_, continuation) in waiting {
            continuation.resume(throwing: MxrError.transport(message: "IPC client closed."))
        }
        let subscribers = eventSubscribers
        eventSubscribers.removeAll()
        for (_, subscriber) in subscribers {
            subscriber.finish()
        }
    }

    public func ping() async throws {
        let data = try await call(.ping)
        guard case .pong = data else {
            throw MxrError.decoding(message: "Unexpected response to Ping.")
        }
    }

    public func daemonIdentity() async throws -> MxrIPCDaemonIdentity {
        let data = try await call(.getDaemonIdentity)
        guard case .daemonIdentity(let identity) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetDaemonIdentity.")
        }
        return identity
    }

    public func status() async throws -> MxrIPCStatus {
        let data = try await call(.getStatus)
        guard case .status(let status) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetStatus.")
        }
        return status
    }

    public func archiveWorkspace() async throws -> MxrWorkspaceIdentity {
        let data = try await call(.getArchiveWorkspace)
        guard case .archiveWorkspace(let workspace) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetArchiveWorkspace.")
        }
        return workspace
    }

    public func listAccounts() async throws -> [MxrIPCAccountSummary] {
        let data = try await call(.listAccounts)
        guard case .accounts(let accounts) = data else {
            throw MxrError.decoding(message: "Unexpected response to ListAccounts.")
        }
        return accounts
    }

    public func listEnvelopes(
        labelID: String? = nil,
        accountID: String? = nil,
        limit: UInt32 = 50,
        offset: UInt32 = 0,
        labelRole: String? = nil
    ) async throws -> [MxrIPCEnvelope] {
        let data = try await call(
            .listEnvelopes(
                labelID: labelID,
                accountID: accountID,
                limit: limit,
                offset: offset,
                labelRole: labelRole
            )
        )
        guard case .envelopes(let envelopes) = data else {
            throw MxrError.decoding(message: "Unexpected response to ListEnvelopes.")
        }
        return envelopes
    }

    public func listLabels(
        accountID: String? = nil,
        allAccounts: Bool = false
    ) async throws -> [MxrIPCLabel] {
        let data = try await call(.listLabels(accountID: accountID, allAccounts: allAccounts))
        guard case .labels(let labels) = data else {
            throw MxrError.decoding(message: "Unexpected response to ListLabels.")
        }
        return labels
    }

    public func systemMailboxCounts(accountID: String? = nil) async throws -> [MxrIPCSystemMailboxCount] {
        let data = try await call(.systemMailboxCounts(accountID: accountID))
        guard case .systemMailboxCounts(let counts) = data else {
            throw MxrError.decoding(message: "Unexpected response to SystemMailboxCounts.")
        }
        return counts
    }

    public func search(
        query: String,
        limit: UInt32 = 50,
        offset: UInt32 = 0,
        accountID: String? = nil,
        mode: String? = nil,
        sort: String? = nil,
        explain: Bool = false,
        limitFromConfig: Bool = false
    ) async throws -> MxrIPCSearchResults {
        let data = try await call(
            .search(
                query: query,
                limit: limit,
                offset: offset,
                accountID: accountID,
                mode: mode,
                sort: sort,
                explain: explain,
                limitFromConfig: limitFromConfig
            )
        )
        guard case .searchResults(let results) = data else {
            throw MxrError.decoding(message: "Unexpected response to Search.")
        }
        return results
    }

    public func getEventChanges(
        since cursor: String? = nil,
        limit: UInt32? = nil
    ) async throws -> MxrLiveChangesResponse {
        let data = try await call(.getEventChanges(since: cursor, limit: limit))
        guard case .eventChanges(let changes) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetEventChanges.")
        }
        return changes
    }

    public func call(
        _ request: MxrIPCRequest,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrIPCResponseData {
        try await enforceSelectionCurrent()
        guard !closed else {
            throw MxrError.transport(message: "IPC connection is closed.")
        }
        let id = nextID
        nextID &+= 1
        let pinnedWorkspace = expectedWorkspace ?? (configuration.enforceWorkspace ? workspaceTracker.current : nil)
        let message = MxrIPCMessage(
            id: id,
            source: configuration.clientKind,
            payload: .request(request),
            expectedWorkspace: pinnedWorkspace
        )
        let wireData = try encodeMessage(message)
        let effectiveTimeout = timeout ?? configuration.requestTimeout

        return try await withThrowingTaskGroup(of: MxrIPCResponseData.self) { group in
            group.addTask {
                try await self.sendAndAwaitResponse(id: id, wireData: wireData)
            }
            group.addTask {
                do {
                    try await Task.sleep(for: .seconds(effectiveTimeout))
                } catch is CancellationError {
                    throw MxrError.cancelled
                }
                await self.cancelPending(id: id, with: MxrError.timeout(seconds: effectiveTimeout))
                throw MxrError.timeout(seconds: effectiveTimeout)
            }
            guard let first = try await group.next() else {
                throw MxrError.cancelled
            }
            group.cancelAll()
            return first
        }
    }

    private func performHandshake() async throws {
        try await withTimeout(seconds: configuration.handshakeTimeout) {
            if let token = self.transport.authToken {
                let authData = try await self.sendSetupRequest(.authenticate(token: token))
                guard case .authenticated = authData else {
                    throw MxrError.protocolMismatch(
                        serverVersion: 0,
                        requiredMin: MxrProtocol.minSupportedVersion,
                        message: "Daemon returned an unexpected authentication response."
                    )
                }
            }

            do {
                let declareData = try await self.sendSetupRequest(
                    .declareClient(
                        kind: self.configuration.clientKind,
                        protocolVersion: self.configuration.protocolVersion
                    )
                )
                guard case .ack = declareData else {
                    throw MxrError.protocolMismatch(
                        serverVersion: 0,
                        requiredMin: MxrProtocol.minSupportedVersion,
                        message: "Daemon rejected DeclareClient handshake."
                    )
                }
            } catch let error as MxrError {
                if case .daemon(let kind, _, let message, _) = error, kind == .unsupported {
                    throw MxrError.protocolMismatch(
                        serverVersion: 0,
                        requiredMin: MxrProtocol.minSupportedVersion,
                        message: message
                    )
                }
                throw error
            }

            if self.configuration.localReadsOnly {
                return
            }
        }

        startReaderLoop()

        if configuration.localReadsOnly {
            let restrictData = try await call(.restrictToLocalReads, timeout: configuration.handshakeTimeout)
            guard case .ack = restrictData else {
                throw MxrError.protocolMismatch(
                    serverVersion: 0,
                    requiredMin: MxrProtocol.minSupportedVersion,
                    message: "Daemon rejected RestrictToLocalReads."
                )
            }
        }

        let serverVersion: Int
        do {
            let identity = try await daemonIdentity()
            serverVersion = identity.protocol_version
        } catch let error as MxrError {
            if case .daemon = error {
                let currentStatus = try await status()
                serverVersion = currentStatus.protocol_version
            } else {
                throw error
            }
        }

        reportedProtocolVersion = serverVersion
        guard MxrProtocol.isCompatible(
            localCurrent: configuration.protocolVersion,
            localMin: MxrProtocol.minSupportedVersion,
            remoteCurrent: serverVersion,
            remoteMin: serverVersion
        ) else {
            throw MxrError.protocolMismatch(
                serverVersion: serverVersion,
                requiredMin: MxrProtocol.minSupportedVersion
            )
        }

        if let workspace = try? await archiveWorkspace() {
            if configuration.enforceWorkspace,
               let expected = workspaceTracker.current,
               expected != workspace {
                throw MxrError.workspaceConflict(
                    message: "Connected daemon serves a different workspace.",
                    expected: expected,
                    actual: workspace
                )
            }
            workspaceTracker.observe(workspace)
            emit(.workspace(workspace))
        }

        try await enforceSelectionCurrent()
        emit(.connected)
    }

    private func sendSetupRequest(_ request: MxrIPCRequest) async throws -> MxrIPCResponseData {
        let message = MxrIPCMessage(
            id: 0,
            source: configuration.clientKind,
            payload: .request(request)
        )
        let encoded = try encodeMessage(message)
        try await transport.sendFrame(encoded)
        let replyBytes = try await transport.receiveFrame()
        let replyMessage = try decodeMessage(replyBytes)
        guard replyMessage.id == 0, case .response(let response) = replyMessage.payload else {
            throw MxrError.framing(message: "Unexpected IPC frame during setup handshake.")
        }
        return try unwrapResponse(response)
    }

    private func startReaderLoop() {
        readerTask = Task { [weak self] in
            guard let self else { return }
            await self.runReaderLoop()
        }
    }

    private func runReaderLoop() async {
        while !Task.isCancelled && !closed {
            do {
                let bytes = try await transport.receiveFrame()
                let message = try decodeMessage(bytes)
                switch message.payload {
                case .response(let response):
                    if let continuation = pending.removeValue(forKey: message.id) {
                        do {
                            continuation.resume(returning: try unwrapResponse(response))
                        } catch {
                            continuation.resume(throwing: error)
                        }
                    }
                case .event(let event):
                    do {
                        try await enforceSelectionCurrent()
                    } catch {
                        break
                    }
                    if event.event == "EventsLagged" {
                        emit(.lagged(skipped: event.skipped ?? 0))
                    } else {
                        emit(.event(cursor: nil, event: event))
                    }
                case .request:
                    break
                }
            } catch is CancellationError {
                break
            } catch let error as MxrError {
                await failConnection(with: error)
                break
            } catch {
                await failConnection(with: .transport(message: error.localizedDescription))
                break
            }
        }
    }

    private func failConnection(with error: MxrError) async {
        guard !closed else { return }
        closed = true
        readerTask = nil
        await transport.close()
        let waiting = pending
        pending.removeAll()
        for (_, continuation) in waiting {
            continuation.resume(throwing: error)
        }
        emit(.disconnected(error))
        let subscribers = eventSubscribers
        eventSubscribers.removeAll()
        for (_, subscriber) in subscribers {
            subscriber.finish()
        }
    }

    private func sendAndAwaitResponse(id: UInt64, wireData: Data) async throws -> MxrIPCResponseData {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                pending[id] = continuation
                Task { [weak self] in
                    guard let self else { return }
                    do {
                        try await self.transport.sendFrame(wireData)
                    } catch {
                        await self.cancelPending(id: id, with: error)
                    }
                }
            }
        } onCancel: {
            Task { [weak self] in
                await self?.cancelPending(id: id, with: MxrError.cancelled)
            }
        }
    }

    private func cancelPending(id: UInt64, with error: Error) {
        if let continuation = pending.removeValue(forKey: id) {
            continuation.resume(throwing: error)
        }
    }

    private func emit(_ item: MxrStreamEvent) {
        for subscriber in eventSubscribers.values {
            subscriber.yield(item)
        }
    }

    private func removeSubscriber(_ id: UUID) {
        eventSubscribers.removeValue(forKey: id)
    }

    private func encodeMessage(_ message: MxrIPCMessage) throws -> Data {
        do {
            return try encoder.encode(message)
        } catch {
            throw MxrError.framing(message: "Could not encode IPC message: \(error.localizedDescription)")
        }
    }

    private func decodeMessage(_ data: Data) throws -> MxrIPCMessage {
        do {
            return try decoder.decode(MxrIPCMessage.self, from: data)
        } catch {
            throw MxrError.decoding(message: "Could not decode IPC frame: \(error.localizedDescription)")
        }
    }

    private func unwrapResponse(_ response: MxrIPCResponse) throws -> MxrIPCResponseData {
        switch response {
        case .ok(let data):
            return data
        case .error(let message, let kind, let code, let retryable, _):
            if code == "workspace_conflict" || code == "workspace_owner_required" {
                throw MxrError.workspaceConflict(
                    message: message,
                    expected: workspaceTracker.current,
                    actual: nil
                )
            }
            if kind == .auth {
                throw MxrError.unauthorized(message: message)
            }
            throw MxrError.daemon(kind: kind, code: code, message: message, retryable: retryable)
        }
    }

    private func enforceSelectionCurrent() async throws {
        do {
            try Self.verifySelection(
                statePath: selectionStatePath,
                expectedGeneration: selectionGeneration
            )
        } catch let error as MxrError {
            if case .selectionChanged = error {
                emit(.selectionChanged)
                await close()
            }
            throw error
        }
    }

    private static func verifySelection(statePath: String?, expectedGeneration: UInt64?) throws {
        let current = try MxrDaemonDiscovery.selectionIsCurrent(
            statePath: statePath,
            expectedGeneration: expectedGeneration
        )
        if !current {
            throw MxrError.selectionChanged(
                message: "Saved connection changed. Close and reopen this client."
            )
        }
    }

    private func withTimeout<T: Sendable>(
        seconds: TimeInterval,
        operation: @escaping @Sendable () async throws -> T
    ) async throws -> T {
        let transport = self.transport
        return try await withTaskCancellationHandler {
            try await withThrowingTaskGroup(of: T.self) { group in
                group.addTask {
                    try await operation()
                }
                group.addTask {
                    try await Task.sleep(for: .seconds(seconds))
                    await transport.close()
                    throw MxrError.timeout(seconds: seconds)
                }
                guard let first = try await group.next() else {
                    throw MxrError.cancelled
                }
                group.cancelAll()
                return first
            }
        } onCancel: {
            Task { await transport.close() }
        }
    }
}
