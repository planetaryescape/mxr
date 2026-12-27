import Foundation
import MxrCore

public struct MxrIPCConfiguration: Sendable {
    public var clientKind: MxrClientKind
    public var protocolVersion: Int
    public var requestTimeout: TimeInterval
    public var handshakeTimeout: TimeInterval
    public var localReadsOnly: Bool
    public var enforceWorkspace: Bool
    public var maxReadRetries: Int
    public var reconnectInitialBackoff: TimeInterval
    public var reconnectMaxBackoff: TimeInterval

    public init(
        clientKind: MxrClientKind = .human,
        protocolVersion: Int = MxrProtocol.currentVersion,
        requestTimeout: TimeInterval = 30,
        handshakeTimeout: TimeInterval = 15,
        localReadsOnly: Bool = false,
        enforceWorkspace: Bool = false,
        maxReadRetries: Int = 1,
        reconnectInitialBackoff: TimeInterval = 0.05,
        reconnectMaxBackoff: TimeInterval = 2.0
    ) {
        self.clientKind = clientKind
        self.protocolVersion = protocolVersion
        self.requestTimeout = max(0.05, requestTimeout)
        self.handshakeTimeout = max(0.05, handshakeTimeout)
        self.localReadsOnly = localReadsOnly
        self.enforceWorkspace = enforceWorkspace
        self.maxReadRetries = max(0, maxReadRetries)
        self.reconnectInitialBackoff = max(0.01, reconnectInitialBackoff)
        self.reconnectMaxBackoff = max(reconnectInitialBackoff, reconnectMaxBackoff)
    }
}

public actor MxrIPCClient {
    public nonisolated let configuration: MxrIPCConfiguration
    public nonisolated let workspaceTracker: MxrWorkspaceTracker
    public nonisolated let isRemote: Bool
    public nonisolated let isOwnHost: Bool

    private var activeTransport: (any MxrIPCFrameTransport)?
    private let transportFactory: (@Sendable () async throws -> any MxrIPCFrameTransport)?
    private let selectionStatePath: String?
    private let selectionGeneration: UInt64?
    private let selectionState: MxrSavedConnectionState?
    private let decoder: JSONDecoder
    private let encoder: JSONEncoder

    private var activeConnectionID = UUID()
    private var handshakeVerified = false
    private var bufferedHandshakeEvents: [MxrStreamEvent] = []
    private var nextID: UInt64 = 1
    private var pending: [UInt64: CheckedContinuation<MxrIPCResponseData, Error>] = [:]
    private var eventSubscribers: [UUID: AsyncStream<MxrStreamEvent>.Continuation] = [:]
    private var readerTask: Task<Void, Never>?
    private var reconnectTask: Task<Void, Never>?
    private var inFlightReconnect: (id: UUID, task: Task<any MxrIPCFrameTransport, Error>)?
    private var closed = false
    private var reportedProtocolVersion: Int?
    private var observedDaemonWorkspace: MxrWorkspaceIdentity?
    private var pinnedWorkspace: MxrWorkspaceIdentity?

    private static let ownHostProbeTimeout: TimeInterval = 1.0

    private init(
        transportFactory: (@Sendable () async throws -> any MxrIPCFrameTransport)?,
        configuration: MxrIPCConfiguration,
        workspaceTracker: MxrWorkspaceTracker,
        selectionStatePath: String?,
        selectionGeneration: UInt64?,
        selectionState: MxrSavedConnectionState?,
        isRemote: Bool,
        isOwnHost: Bool,
        pinnedWorkspace: MxrWorkspaceIdentity?
    ) {
        self.activeTransport = nil
        self.transportFactory = transportFactory
        self.configuration = configuration
        self.workspaceTracker = workspaceTracker
        self.selectionStatePath = selectionStatePath
        self.selectionGeneration = selectionGeneration
        self.selectionState = selectionState
        self.isRemote = isRemote
        self.isOwnHost = isOwnHost
        self.pinnedWorkspace = pinnedWorkspace
        self.decoder = MxrJSON.makeDecoder()
        self.encoder = MxrJSON.makeEncoder()
    }

    public static func connect(
        configuration: MxrIPCConfiguration = MxrIPCConfiguration(),
        configDir: String? = nil,
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) async throws -> MxrIPCClient {
        let target = try MxrDaemonDiscovery.resolve(configDir: configDir, environment: environment)
        if case .pairedRemote(_, _, _, let expectedWorkspace?, _, let statePath, let generation, let state) = target,
           let hostID = state?.selected?.host_id,
           !hostID.isEmpty {
            let localSocketPath = MxrDaemonDiscovery.defaultSocketPath(environment: environment)
            if let ownHostClient = try? await probeOwnHostLocal(
                socketPath: localSocketPath,
                expectedWorkspace: expectedWorkspace,
                configuration: configuration,
                selectionStatePath: statePath,
                selectionGeneration: generation,
                selectionState: state
            ) {
                return ownHostClient
            }
        }
        return try await connect(target: target, configuration: configuration)
    }

    public static func connect(
        target: MxrDaemonTarget,
        configuration: MxrIPCConfiguration = MxrIPCConfiguration(),
        workspaceTracker: MxrWorkspaceTracker? = nil
    ) async throws -> MxrIPCClient {
        try verifySelection(
            statePath: target.selectionStatePath,
            expectedGeneration: target.selectionGeneration,
            expectedState: target.selectionState
        )
        let factory = makeTransportFactory(for: target, configuration: configuration)
        let transport = try await factory()
        let initialWorkspace: MxrWorkspaceIdentity?
        switch target {
        case .unixSocket:
            initialWorkspace = nil
        case .pairedRemote(_, _, _, let expectedWorkspace, _, _, _, _):
            initialWorkspace = expectedWorkspace
        }

        return try await connectInternal(
            transport: transport,
            transportFactory: factory,
            configuration: configuration,
            workspaceTracker: workspaceTracker ?? MxrWorkspaceTracker(initial: initialWorkspace),
            selectionStatePath: target.selectionStatePath,
            selectionGeneration: target.selectionGeneration,
            selectionState: target.selectionState,
            isRemote: target.isRemote,
            isOwnHost: false,
            pinnedWorkspace: configuration.enforceWorkspace ? initialWorkspace : nil,
            handshakeTimeoutOverride: nil
        )
    }

    public static func connect(
        transport: any MxrIPCFrameTransport,
        configuration: MxrIPCConfiguration = MxrIPCConfiguration(),
        workspaceTracker: MxrWorkspaceTracker = MxrWorkspaceTracker(),
        selectionStatePath: String? = nil,
        selectionGeneration: UInt64? = nil
    ) async throws -> MxrIPCClient {
        try verifySelection(
            statePath: selectionStatePath,
            expectedGeneration: selectionGeneration,
            expectedState: nil
        )
        return try await connectInternal(
            transport: transport,
            transportFactory: nil,
            configuration: configuration,
            workspaceTracker: workspaceTracker,
            selectionStatePath: selectionStatePath,
            selectionGeneration: selectionGeneration,
            selectionState: nil,
            isRemote: false,
            isOwnHost: false,
            pinnedWorkspace: configuration.enforceWorkspace ? workspaceTracker.current : nil,
            handshakeTimeoutOverride: nil
        )
    }

    private static func probeOwnHostLocal(
        socketPath: String,
        expectedWorkspace: MxrWorkspaceIdentity,
        configuration: MxrIPCConfiguration,
        selectionStatePath: String?,
        selectionGeneration: UInt64?,
        selectionState: MxrSavedConnectionState?
    ) async throws -> MxrIPCClient? {
        let probeTimeout = min(configuration.handshakeTimeout, ownHostProbeTimeout)
        let target = MxrDaemonTarget.unixSocket(
            path: socketPath,
            selectionStatePath: selectionStatePath,
            selectionGeneration: selectionGeneration,
            selectionState: selectionState
        )
        let factory = makeTransportFactory(for: target, configuration: configuration)
        let transport = try await MxrUnixSocketTransport.connect(path: socketPath)
        let probeClient = try await connectInternal(
            transport: transport,
            transportFactory: factory,
            configuration: configuration,
            workspaceTracker: MxrWorkspaceTracker(initial: expectedWorkspace),
            selectionStatePath: selectionStatePath,
            selectionGeneration: selectionGeneration,
            selectionState: selectionState,
            isRemote: false,
            isOwnHost: true,
            pinnedWorkspace: expectedWorkspace,
            handshakeTimeoutOverride: probeTimeout
        )
        let observed = await probeClient.currentObservedWorkspace()
        if observed == expectedWorkspace {
            return probeClient
        }
        await probeClient.close()
        return nil
    }

    private static func makeTransportFactory(
        for target: MxrDaemonTarget,
        configuration: MxrIPCConfiguration
    ) -> @Sendable () async throws -> any MxrIPCFrameTransport {
        switch target {
        case .unixSocket(let path, _, _, _):
            return {
                try await MxrUnixSocketTransport.connect(path: path)
            }
        case .pairedRemote(let origin, let clientID, let secret, _, let allowInsecureLoopback, _, _, _):
            let timeout = configuration.handshakeTimeout
            return {
                try await MxrWSSIPCTransport.connect(
                    origin: origin,
                    clientID: clientID,
                    secret: secret,
                    allowInsecureLoopback: allowInsecureLoopback,
                    timeout: timeout
                )
            }
        }
    }

    private static func connectInternal(
        transport: any MxrIPCFrameTransport,
        transportFactory: (@Sendable () async throws -> any MxrIPCFrameTransport)?,
        configuration: MxrIPCConfiguration,
        workspaceTracker: MxrWorkspaceTracker,
        selectionStatePath: String?,
        selectionGeneration: UInt64?,
        selectionState: MxrSavedConnectionState?,
        isRemote: Bool,
        isOwnHost: Bool,
        pinnedWorkspace: MxrWorkspaceIdentity?,
        handshakeTimeoutOverride: TimeInterval?
    ) async throws -> MxrIPCClient {
        let client = MxrIPCClient(
            transportFactory: transportFactory,
            configuration: configuration,
            workspaceTracker: workspaceTracker,
            selectionStatePath: selectionStatePath,
            selectionGeneration: selectionGeneration,
            selectionState: selectionState,
            isRemote: isRemote,
            isOwnHost: isOwnHost,
            pinnedWorkspace: pinnedWorkspace
        )
        do {
            try await client.performHandshake(
                on: transport,
                emitConnected: true,
                timeoutOverride: handshakeTimeoutOverride
            )
            return client
        } catch {
            await transport.close()
            await client.close()
            throw error
        }
    }

    public var daemonProtocolVersion: Int? {
        reportedProtocolVersion
    }

    public func currentObservedWorkspace() -> MxrWorkspaceIdentity? {
        observedDaemonWorkspace
    }

    public func pinWorkspace(_ workspace: MxrWorkspaceIdentity) {
        pinnedWorkspace = workspace
    }

    public func clearPinnedWorkspace() {
        pinnedWorkspace = nil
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
        handshakeVerified = false
        bufferedHandshakeEvents.removeAll()
        reconnectTask?.cancel()
        reconnectTask = nil
        inFlightReconnect?.task.cancel()
        inFlightReconnect = nil
        readerTask?.cancel()
        readerTask = nil
        let transport = activeTransport
        activeTransport = nil
        await transport?.close()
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

    public func status(timeout: TimeInterval? = nil) async throws -> MxrIPCStatus {
        let data = try await call(.getStatus, timeout: timeout)
        guard case .status(let status) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetStatus.")
        }
        return status
    }

    public func archiveWorkspace(timeout: TimeInterval? = nil) async throws -> MxrWorkspaceIdentity {
        let data = try await call(.getArchiveWorkspace, timeout: timeout)
        guard case .archiveWorkspace(let workspace) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetArchiveWorkspace.")
        }
        return workspace
    }

    public func listAccounts(expectedWorkspace: MxrWorkspaceIdentity? = nil, timeout: TimeInterval? = nil) async throws -> [MxrIPCAccountSummary] {
        let data = try await call(.listAccounts, expectedWorkspace: expectedWorkspace, timeout: timeout)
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
        labelRole: String? = nil,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> [MxrIPCEnvelope] {
        let data = try await call(
            .listEnvelopes(
                labelID: labelID,
                accountID: accountID,
                limit: limit,
                offset: offset,
                labelRole: labelRole
            ),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .envelopes(let envelopes) = data else {
            throw MxrError.decoding(message: "Unexpected response to ListEnvelopes.")
        }
        return envelopes
    }

    public func listLabels(
        accountID: String? = nil,
        allAccounts: Bool = false,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> [MxrIPCLabel] {
        let data = try await call(
            .listLabels(accountID: accountID, allAccounts: allAccounts),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .labels(let labels) = data else {
            throw MxrError.decoding(message: "Unexpected response to ListLabels.")
        }
        return labels
    }

    public func systemMailboxCounts(
        accountID: String? = nil,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> [MxrIPCSystemMailboxCount] {
        let data = try await call(
            .systemMailboxCounts(accountID: accountID),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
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
        limitFromConfig: Bool = false,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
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
            ),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .searchResults(let results) = data else {
            throw MxrError.decoding(message: "Unexpected response to Search.")
        }
        return results
    }

    public func listCalendarEvents(
        accountID: String? = nil,
        limit: UInt32 = 50,
        sinceUTC: Int64? = nil,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> [MxrCalendarEvent] {
        let data = try await call(
            .listCalendarEvents(accountID: accountID, limit: limit, sinceUTC: sinceUTC),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .calendarEvents(let events) = data else {
            throw MxrError.decoding(message: "Unexpected response to ListCalendarEvents.")
        }
        return events
    }

    public func exportCalendarIcs(
        messageID: String,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalendarIcsResponse {
        let data = try await call(
            .exportCalendarIcs(messageID: messageID),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .calendarIcs(let payload) = data else {
            throw MxrError.decoding(message: "Unexpected response to ExportCalendarIcs.")
        }
        return payload
    }

    public func fetchCalDavStatus(
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalDavStatus {
        let data = try await call(
            .getCalDavStatus,
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .calDavStatus(let status) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetCalDavStatus.")
        }
        return status
    }

    public func listCalDavEvents(
        startUTC: Int64? = nil,
        endUTC: Int64? = nil,
        limit: UInt32 = 200,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalDavEventsResponse {
        let data = try await call(
            .listCalDavEvents(startUTC: startUTC, endUTC: endUTC, limit: limit),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .calDavEvents(let payload) = data else {
            throw MxrError.decoding(message: "Unexpected response to ListCalDavEvents.")
        }
        return payload
    }

    public func setCalDavConnection(
        _ connection: MxrCalDavConnection?,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalDavStatus {
        let data = try await call(
            .setCalDavConnection(connection: connection),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .calDavStatus(let status) = data else {
            throw MxrError.decoding(message: "Unexpected response to SetCalDavConnection.")
        }
        return status
    }

    public func pushCalendarEventToCalDav(
        messageID: String,
        dryRun: Bool = false,
        force: Bool = false,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalDavWriteResult {
        let data = try await call(
            .pushCalendarEventCalDav(messageID: messageID, dryRun: dryRun, force: force),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .calDavWrite(let result) = data else {
            throw MxrError.decoding(message: "Unexpected response to PushCalendarEventCalDav.")
        }
        return result
    }

    public func deleteCalendarEventFromCalDav(
        messageID: String,
        dryRun: Bool = false,
        force: Bool = false,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrCalDavWriteResult {
        let data = try await call(
            .deleteCalendarEventCalDav(messageID: messageID, dryRun: dryRun, force: force),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .calDavWrite(let result) = data else {
            throw MxrError.decoding(message: "Unexpected response to DeleteCalendarEventCalDav.")
        }
        return result
    }

    public func getEventChanges(
        since cursor: String? = nil,
        limit: UInt32? = nil,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrLiveChangesResponse {
        let data = try await call(
            .getEventChanges(since: cursor, limit: limit),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .eventChanges(let changes) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetEventChanges.")
        }
        return changes
    }

    public func call(
        _ request: MxrIPCRequest,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil,
        allowRetry: Bool? = nil
    ) async throws -> MxrIPCResponseData {
        if Task.isCancelled {
            throw MxrError.cancelled
        }
        try await enforceSelectionCurrent()
        guard !closed else {
            throw MxrError.transport(message: "IPC connection is closed.")
        }

        let resolvedExpectedWorkspace = expectedWorkspace
            ?? pinnedWorkspace
            ?? (configuration.enforceWorkspace ? workspaceTracker.current : nil)
        let shouldRetry = (allowRetry ?? request.isSafeRead) && request.isSafeRead && transportFactory != nil
        let maxAttempts = shouldRetry ? (1 + configuration.maxReadRetries) : 1
        let effectiveTimeout = timeout ?? configuration.requestTimeout
        let deadline = Date().addingTimeInterval(effectiveTimeout)

        if let resolvedExpectedWorkspace, request.requiresWorkspaceVerification {
            try await verifyWorkspaceMatches(
                resolvedExpectedWorkspace,
                deadline: deadline,
                totalTimeout: effectiveTimeout
            )
        }

        var attempt = 0
        while true {
            attempt += 1
            if Task.isCancelled {
                throw MxrError.cancelled
            }
            try await enforceSelectionCurrent()
            let remainingBeforeConnect = try remainingBudget(until: deadline, totalTimeout: effectiveTimeout)
            let transport = try await ensureConnectedTransport(timeout: remainingBeforeConnect)
            let remainingBeforeSend = try remainingBudget(until: deadline, totalTimeout: effectiveTimeout)
            do {
                let result = try await sendSingleCall(
                    request,
                    on: transport,
                    expectedWorkspace: resolvedExpectedWorkspace,
                    timeout: remainingBeforeSend
                )
                _ = try remainingBudget(until: deadline, totalTimeout: effectiveTimeout)
                return result
            } catch let error as MxrError {
                let isDisconnect: Bool
                switch error {
                case .transport, .unreachable:
                    isDisconnect = true
                default:
                    isDisconnect = false
                }
                if shouldRetry && attempt < maxAttempts && isDisconnect && !closed && !Task.isCancelled {
                    try await enforceSelectionCurrent()
                    let remainingForReconnect = try remainingBudget(until: deadline, totalTimeout: effectiveTimeout)
                    _ = try await reconnectNow(timeout: remainingForReconnect)
                    continue
                }
                throw error
            }
        }
    }

    private func remainingBudget(until deadline: Date, totalTimeout: TimeInterval) throws -> TimeInterval {
        let remaining = deadline.timeIntervalSinceNow
        if remaining <= 0 {
            throw MxrError.timeout(seconds: totalTimeout)
        }
        return remaining
    }

    private func verifyWorkspaceMatches(
        _ expected: MxrWorkspaceIdentity,
        deadline: Date,
        totalTimeout: TimeInterval
    ) async throws {
        if let observed = observedDaemonWorkspace, observed != expected {
            throw MxrError.workspaceConflict(
                message: "Connected daemon serves a different workspace.",
                expected: expected,
                actual: observed
            )
        }
        let remainingForConnect = try remainingBudget(until: deadline, totalTimeout: totalTimeout)
        let transport = try await ensureConnectedTransport(timeout: remainingForConnect)
        let remainingForQuery = try remainingBudget(until: deadline, totalTimeout: totalTimeout)
        if let data = try? await sendSingleCall(
            .getArchiveWorkspace,
            on: transport,
            expectedWorkspace: nil,
            timeout: remainingForQuery
        ), case .archiveWorkspace(let actual) = data {
            observedDaemonWorkspace = actual
            if actual != expected {
                throw MxrError.workspaceConflict(
                    message: "Connected daemon serves a different workspace.",
                    expected: expected,
                    actual: actual
                )
            }
        }
    }

    private func ensureConnectedTransport(timeout: TimeInterval? = nil) async throws -> any MxrIPCFrameTransport {
        guard !closed else {
            throw MxrError.transport(message: "IPC connection is closed.")
        }
        if let activeTransport, handshakeVerified {
            return activeTransport
        }
        guard transportFactory != nil else {
            throw MxrError.transport(message: "IPC connection is closed.")
        }
        return try await reconnectNow(timeout: timeout)
    }

    @discardableResult
    private func reconnectNow(timeout: TimeInterval? = nil) async throws -> any MxrIPCFrameTransport {
        guard !closed else {
            throw MxrError.transport(message: "IPC connection is closed.")
        }
        if let existing = inFlightReconnect {
            return try await existing.task.value
        }
        guard let transportFactory else {
            throw MxrError.transport(message: "IPC transport cannot reconnect.")
        }
        try await enforceSelectionCurrent()

        let reconnectID = UUID()
        let handshakeTimeoutOverride = timeout.map { min(configuration.handshakeTimeout, $0) }
        let task = Task<any MxrIPCFrameTransport, Error> { [weak self] in
            guard let self else {
                throw MxrError.transport(message: "IPC client closed.")
            }
            return try await self.executeReconnect(
                reconnectID: reconnectID,
                transportFactory: transportFactory,
                handshakeTimeoutOverride: handshakeTimeoutOverride
            )
        }
        inFlightReconnect = (id: reconnectID, task: task)
        do {
            let transport = try await task.value
            if inFlightReconnect?.id == reconnectID {
                inFlightReconnect = nil
            }
            return transport
        } catch {
            if inFlightReconnect?.id == reconnectID {
                inFlightReconnect = nil
            }
            throw error
        }
    }

    private func executeReconnect(
        reconnectID: UUID,
        transportFactory: @escaping @Sendable () async throws -> any MxrIPCFrameTransport,
        handshakeTimeoutOverride: TimeInterval?
    ) async throws -> any MxrIPCFrameTransport {
        try await enforceSelectionCurrent()
        let oldTransport = activeTransport
        activeTransport = nil
        handshakeVerified = false
        bufferedHandshakeEvents.removeAll()
        readerTask?.cancel()
        readerTask = nil
        await oldTransport?.close()

        let freshTransport = try await transportFactory()
        guard !closed, inFlightReconnect?.id == reconnectID else {
            await freshTransport.close()
            throw MxrError.transport(message: "IPC client closed.")
        }
        do {
            try await performHandshake(
                on: freshTransport,
                emitConnected: true,
                timeoutOverride: handshakeTimeoutOverride
            )
            guard !closed, inFlightReconnect?.id == reconnectID else {
                if activeTransport.map({ ObjectIdentifier($0 as AnyObject) }) == ObjectIdentifier(freshTransport as AnyObject) {
                    activeTransport = nil
                }
                handshakeVerified = false
                await freshTransport.close()
                throw MxrError.transport(message: "IPC client closed.")
            }
            return freshTransport
        } catch {
            handshakeVerified = false
            bufferedHandshakeEvents.removeAll()
            if activeTransport.map({ ObjectIdentifier($0 as AnyObject) }) == ObjectIdentifier(freshTransport as AnyObject) {
                activeTransport = nil
            }
            await freshTransport.close()
            throw error
        }
    }

    private func sendSingleCall(
        _ request: MxrIPCRequest,
        on transport: any MxrIPCFrameTransport,
        expectedWorkspace: MxrWorkspaceIdentity?,
        timeout: TimeInterval
    ) async throws -> MxrIPCResponseData {
        let id = nextID
        nextID &+= 1
        let message = MxrIPCMessage(
            id: id,
            source: configuration.clientKind,
            payload: .request(request),
            expectedWorkspace: expectedWorkspace
        )
        let wireData = try encodeMessage(message)

        return try await withThrowingTaskGroup(of: MxrIPCResponseData.self) { group in
            group.addTask {
                try await self.sendAndAwaitResponse(id: id, wireData: wireData, on: transport)
            }
            group.addTask {
                do {
                    try await Task.sleep(for: .seconds(timeout))
                } catch is CancellationError {
                    throw MxrError.cancelled
                }
                await self.cancelPending(id: id, with: MxrError.timeout(seconds: timeout))
                throw MxrError.timeout(seconds: timeout)
            }
            guard let first = try await group.next() else {
                throw MxrError.cancelled
            }
            group.cancelAll()
            return first
        }
    }

    private func performHandshake(
        on transport: any MxrIPCFrameTransport,
        emitConnected: Bool,
        timeoutOverride: TimeInterval? = nil
    ) async throws {
        let effectiveHandshakeTimeout = timeoutOverride ?? configuration.handshakeTimeout
        handshakeVerified = false
        bufferedHandshakeEvents.removeAll()

        try await withTimeout(seconds: effectiveHandshakeTimeout, transport: transport) {
            if let token = transport.authToken {
                let authData = try await self.sendSetupRequest(.authenticate(token: token), on: transport)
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
                    ),
                    on: transport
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
        }

        let connectionID = UUID()
        activeConnectionID = connectionID
        startReaderLoop(connectionID: connectionID, transport: transport)

        if configuration.localReadsOnly {
            let restrictData = try await sendSingleCall(
                .restrictToLocalReads,
                on: transport,
                expectedWorkspace: nil,
                timeout: effectiveHandshakeTimeout
            )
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
            let identityData = try await sendSingleCall(
                .getDaemonIdentity,
                on: transport,
                expectedWorkspace: nil,
                timeout: effectiveHandshakeTimeout
            )
            guard case .daemonIdentity(let identity) = identityData else {
                throw MxrError.decoding(message: "Unexpected response to GetDaemonIdentity.")
            }
            serverVersion = identity.protocol_version
        } catch let error as MxrError {
            if case .daemon = error {
                let statusData = try await sendSingleCall(
                    .getStatus,
                    on: transport,
                    expectedWorkspace: nil,
                    timeout: effectiveHandshakeTimeout
                )
                guard case .status(let currentStatus) = statusData else {
                    throw MxrError.decoding(message: "Unexpected response to GetStatus.")
                }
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

        var verifiedWorkspace: MxrWorkspaceIdentity?
        if let wsData = try? await sendSingleCall(
            .getArchiveWorkspace,
            on: transport,
            expectedWorkspace: nil,
            timeout: effectiveHandshakeTimeout
        ), case .archiveWorkspace(let workspace) = wsData {
            let requiredWorkspace = pinnedWorkspace ?? (configuration.enforceWorkspace ? workspaceTracker.current : nil)
            if let requiredWorkspace, requiredWorkspace != workspace {
                throw MxrError.workspaceConflict(
                    message: "Connected daemon serves a different workspace.",
                    expected: requiredWorkspace,
                    actual: workspace
                )
            }
            observedDaemonWorkspace = workspace
            verifiedWorkspace = workspace
        }

        try await enforceSelectionCurrent()
        guard !closed, activeConnectionID == connectionID else {
            throw MxrError.transport(message: "IPC connection superseded during handshake.")
        }

        activeTransport = transport
        handshakeVerified = true
        if let verifiedWorkspace {
            workspaceTracker.observe(verifiedWorkspace)
            emit(.workspace(verifiedWorkspace))
        }
        if emitConnected {
            emit(.connected)
        }
        let queuedEvents = bufferedHandshakeEvents
        bufferedHandshakeEvents.removeAll()
        for queued in queuedEvents {
            emit(queued)
        }
    }

    private func sendSetupRequest(
        _ request: MxrIPCRequest,
        on transport: any MxrIPCFrameTransport
    ) async throws -> MxrIPCResponseData {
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

    private func startReaderLoop(connectionID: UUID, transport: any MxrIPCFrameTransport) {
        readerTask?.cancel()
        readerTask = Task { [weak self] in
            guard let self else { return }
            await self.runReaderLoop(connectionID: connectionID, transport: transport)
        }
    }

    private func runReaderLoop(connectionID: UUID, transport: any MxrIPCFrameTransport) async {
        while !Task.isCancelled && !closed && activeConnectionID == connectionID {
            do {
                let bytes = try await transport.receiveFrame()
                guard activeConnectionID == connectionID else { break }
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
                    let streamEvent: MxrStreamEvent = event.event == "EventsLagged"
                        ? .lagged(skipped: event.skipped ?? 0)
                        : .event(cursor: nil, event: event)
                    if handshakeVerified {
                        emit(streamEvent)
                    } else {
                        bufferedHandshakeEvents.append(streamEvent)
                    }
                case .request:
                    break
                }
            } catch is CancellationError {
                break
            } catch let error as MxrError {
                await handleTransportFailure(connectionID: connectionID, transport: transport, error: error)
                break
            } catch {
                await handleTransportFailure(
                    connectionID: connectionID,
                    transport: transport,
                    error: .transport(message: error.localizedDescription)
                )
                break
            }
        }
    }

    private func handleTransportFailure(
        connectionID: UUID,
        transport: any MxrIPCFrameTransport,
        error: MxrError
    ) async {
        guard !closed, activeConnectionID == connectionID else { return }
        activeTransport = nil
        handshakeVerified = false
        bufferedHandshakeEvents.removeAll()
        readerTask = nil
        await transport.close()

        let waiting = pending
        pending.removeAll()
        for (_, continuation) in waiting {
            continuation.resume(throwing: error)
        }

        emit(.disconnected(error))

        if transportFactory == nil {
            closed = true
            let subscribers = eventSubscribers
            eventSubscribers.removeAll()
            for (_, subscriber) in subscribers {
                subscriber.finish()
            }
            return
        }

        if !eventSubscribers.isEmpty {
            scheduleBackgroundReconnect()
        }
    }

    private func scheduleBackgroundReconnect() {
        guard !closed, transportFactory != nil, reconnectTask == nil, !eventSubscribers.isEmpty else {
            return
        }
        reconnectTask = Task { [weak self] in
            guard let self else { return }
            await self.runReconnectLoop()
        }
    }

    private func runReconnectLoop() async {
        defer { reconnectTask = nil }
        var backoff = configuration.reconnectInitialBackoff
        while !Task.isCancelled && !closed && !eventSubscribers.isEmpty && activeTransport == nil {
            do {
                try await Task.sleep(for: .seconds(backoff))
            } catch {
                break
            }
            if Task.isCancelled || closed || eventSubscribers.isEmpty || activeTransport != nil {
                break
            }
            do {
                _ = try await reconnectNow()
                break
            } catch let error as MxrError {
                if error.isTerminalAuthOrProtocol {
                    await close()
                    break
                }
                emit(.disconnected(error))
            } catch {
                emit(.disconnected(.transport(message: error.localizedDescription)))
            }
            backoff = min(configuration.reconnectMaxBackoff, backoff * 2.0)
        }
    }

    private func sendAndAwaitResponse(
        id: UInt64,
        wireData: Data,
        on transport: any MxrIPCFrameTransport
    ) async throws -> MxrIPCResponseData {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                pending[id] = continuation
                Task { [weak self] in
                    guard let self else { return }
                    do {
                        try await transport.sendFrame(wireData)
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
        if eventSubscribers.isEmpty {
            reconnectTask?.cancel()
            reconnectTask = nil
        }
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
                    expected: pinnedWorkspace ?? workspaceTracker.current,
                    actual: observedDaemonWorkspace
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
                expectedGeneration: selectionGeneration,
                expectedState: selectionState
            )
        } catch let error as MxrError {
            if case .selectionChanged = error {
                emit(.selectionChanged)
                await close()
            }
            throw error
        }
    }

    private static func verifySelection(
        statePath: String?,
        expectedGeneration: UInt64?,
        expectedState: MxrSavedConnectionState?
    ) throws {
        let current = try MxrDaemonDiscovery.selectionIsCurrent(
            statePath: statePath,
            expectedGeneration: expectedGeneration,
            expectedState: expectedState
        )
        if !current {
            throw MxrError.selectionChanged(
                message: "Saved connection changed. Close and reopen this client."
            )
        }
    }

    private func withTimeout<T: Sendable>(
        seconds: TimeInterval,
        transport: any MxrIPCFrameTransport,
        operation: @escaping @Sendable () async throws -> T
    ) async throws -> T {
        try await withTaskCancellationHandler {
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
