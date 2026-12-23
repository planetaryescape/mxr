import Foundation
import MxrCore

public struct MxrSSEFrame: Sendable, Equatable {
    public let event: String
    public let id: String?
    public let data: String

    public init(event: String, id: String?, data: String) {
        self.event = event
        self.id = id
        self.data = data
    }
}

public struct MxrSSEParser: Sendable {
    private var currentEventName = "message"
    private var currentID: String?
    private var dataLines: [String] = []

    public init() {}

    public mutating func feedLine(_ rawLine: String) -> MxrSSEFrame? {
        let line = rawLine.hasSuffix("\r") ? String(rawLine.dropLast()) : rawLine
        if line.isEmpty {
            return flush()
        }
        if line.hasPrefix(":") {
            return nil
        }
        if line.hasPrefix("event:") {
            currentEventName = line.dropFirst(6).trimmingCharacters(in: .whitespaces)
        } else if line.hasPrefix("id:") {
            currentID = line.dropFirst(3).trimmingCharacters(in: .whitespaces)
        } else if line.hasPrefix("data:") {
            var value = String(line.dropFirst(5))
            if value.hasPrefix(" ") {
                value.removeFirst()
            }
            dataLines.append(value)
        }
        return nil
    }

    public mutating func flush() -> MxrSSEFrame? {
        defer {
            currentEventName = "message"
            currentID = nil
            dataLines.removeAll(keepingCapacity: true)
        }
        guard !dataLines.isEmpty else { return nil }
        let payload = dataLines.joined(separator: "\n")
        let normalizedID = currentID.flatMap { $0.isEmpty ? nil : $0 }
        return MxrSSEFrame(event: currentEventName, id: normalizedID, data: payload)
    }
}

public struct MxrSSEConfiguration: @unchecked Sendable {
    public var initialBackoffSeconds: Double
    public var maxBackoffSeconds: Double
    public var stableConnectionResetSeconds: Double
    public var requestTimeoutSeconds: TimeInterval
    public var protocolClasses: [AnyClass]?

    public init(
        initialBackoffSeconds: Double = 0.5,
        maxBackoffSeconds: Double = 30.0,
        stableConnectionResetSeconds: Double = 5.0,
        requestTimeoutSeconds: TimeInterval = 75,
        protocolClasses: [AnyClass]? = nil
    ) {
        self.initialBackoffSeconds = max(0.01, initialBackoffSeconds)
        self.maxBackoffSeconds = max(initialBackoffSeconds, maxBackoffSeconds)
        self.stableConnectionResetSeconds = max(0, stableConnectionResetSeconds)
        self.requestTimeoutSeconds = requestTimeoutSeconds
        self.protocolClasses = protocolClasses
    }
}

public protocol MxrSSELineTransport: Sendable {
    func openStream(for request: URLRequest) async throws -> (
        statusCode: Int,
        headers: [String: String],
        lines: AsyncThrowingStream<String, Error>
    )
}

public final class MxrURLSessionSSETransport: MxrSSELineTransport, @unchecked Sendable {
    private let session: URLSession

    public init(configuration: MxrSSEConfiguration = MxrSSEConfiguration()) {
        let sessionConfig = URLSessionConfiguration.default
        if let protocolClasses = configuration.protocolClasses {
            sessionConfig.protocolClasses = protocolClasses
        }
        sessionConfig.timeoutIntervalForRequest = configuration.requestTimeoutSeconds
        sessionConfig.timeoutIntervalForResource = 0
        sessionConfig.httpCookieAcceptPolicy = .never
        sessionConfig.httpShouldSetCookies = false
        self.session = URLSession(configuration: sessionConfig)
    }

    public func openStream(for request: URLRequest) async throws -> (
        statusCode: Int,
        headers: [String: String],
        lines: AsyncThrowingStream<String, Error>
    ) {
        let (bytes, response): (URLSession.AsyncBytes, URLResponse)
        do {
            (bytes, response) = try await session.bytes(for: request)
        } catch is CancellationError {
            throw MxrError.cancelled
        } catch let error as URLError where error.code == .cancelled {
            throw MxrError.cancelled
        } catch {
            throw MxrError.unreachable(host: request.url?.host ?? "event stream", detail: error.localizedDescription)
        }
        guard let http = response as? HTTPURLResponse else {
            throw MxrError.unreachable(host: request.url?.host ?? "event stream")
        }
        var headers: [String: String] = [:]
        for (key, value) in http.allHeaderFields {
            headers[String(describing: key)] = String(describing: value)
        }
        let stream = AsyncThrowingStream<String, Error> { continuation in
            let readerTask = Task {
                do {
                    var lineBytes: [UInt8] = []
                    lineBytes.reserveCapacity(256)
                    for try await byte in bytes {
                        if byte == 0x0A {
                            if lineBytes.last == 0x0D {
                                lineBytes.removeLast()
                            }
                            let line = String(decoding: lineBytes, as: UTF8.self)
                            lineBytes.removeAll(keepingCapacity: true)
                            continuation.yield(line)
                        } else {
                            lineBytes.append(byte)
                        }
                    }
                    if !lineBytes.isEmpty {
                        if lineBytes.last == 0x0D {
                            lineBytes.removeLast()
                        }
                        continuation.yield(String(decoding: lineBytes, as: UTF8.self))
                    }
                    continuation.finish()
                } catch is CancellationError {
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in
                readerTask.cancel()
            }
        }
        return (http.statusCode, headers, stream)
    }
}

public actor MxrSSEStream {
    private let client: MxrHTTPClient
    private let configuration: MxrSSEConfiguration
    private let transport: any MxrSSELineTransport
    private var lastCursor: String?
    private var lastWorkspaceGeneration: UInt64
    private var activeSubscriptionID: UUID?
    private var activeFinish: (@Sendable () -> Void)?
    private var streamTask: Task<Void, Never>?

    public init(
        client: MxrHTTPClient,
        configuration: MxrSSEConfiguration = MxrSSEConfiguration(),
        transport: (any MxrSSELineTransport)? = nil
    ) {
        self.client = client
        self.configuration = configuration
        self.transport = transport ?? MxrURLSessionSSETransport(configuration: configuration)
        self.lastWorkspaceGeneration = client.workspaceTracker.generation
    }

    public func currentCursor() -> String? {
        lastCursor
    }

    public func start(onUpdate: @escaping @Sendable (MxrStreamEvent) async -> Void) {
        _ = startSubscription(onUpdate: onUpdate, onFinish: nil)
    }

    public func events() -> AsyncStream<MxrStreamEvent> {
        let subscriptionID = UUID()
        return AsyncStream { continuation in
            Task { [weak self] in
                guard let self else {
                    continuation.finish()
                    return
                }
                await self.startSubscription(
                    id: subscriptionID,
                    onUpdate: { update in
                        continuation.yield(update)
                    },
                    onFinish: {
                        continuation.finish()
                    }
                )
            }
            continuation.onTermination = { [weak self] _ in
                Task { await self?.stop(subscriptionID: subscriptionID) }
            }
        }
    }

    public func stop() {
        stopActiveSubscription()
    }

    private func stop(subscriptionID: UUID) {
        guard activeSubscriptionID == subscriptionID else { return }
        stopActiveSubscription()
    }

    private func stopActiveSubscription() {
        let finish = activeFinish
        activeSubscriptionID = nil
        activeFinish = nil
        streamTask?.cancel()
        streamTask = nil
        finish?()
    }

    @discardableResult
    private func startSubscription(
        id: UUID = UUID(),
        onUpdate: @escaping @Sendable (MxrStreamEvent) async -> Void,
        onFinish: (@Sendable () -> Void)?
    ) -> UUID {
        stopActiveSubscription()
        activeSubscriptionID = id
        activeFinish = onFinish
        streamTask = Task { [weak self] in
            guard let self else {
                onFinish?()
                return
            }
            await self.runLoop(subscriptionID: id, onUpdate: onUpdate)
            await self.finishIfActive(subscriptionID: id)
        }
        return id
    }

    private func finishIfActive(subscriptionID: UUID) {
        guard activeSubscriptionID == subscriptionID else { return }
        let finish = activeFinish
        activeSubscriptionID = nil
        activeFinish = nil
        streamTask = nil
        finish?()
    }

    private func runLoop(
        subscriptionID: UUID,
        onUpdate: @escaping @Sendable (MxrStreamEvent) async -> Void
    ) async {
        var backoff = configuration.initialBackoffSeconds
        while !Task.isCancelled && activeSubscriptionID == subscriptionID {
            let connectedAt = Date()
            do {
                try await runOneStream(onUpdate: onUpdate)
                if Task.isCancelled || activeSubscriptionID != subscriptionID { break }
                await onUpdate(.disconnected(nil))
            } catch is CancellationError {
                break
            } catch let error as MxrError {
                if error == .cancelled || activeSubscriptionID != subscriptionID {
                    break
                }
                await onUpdate(.disconnected(error))
                if error.isTerminalAuthOrProtocol {
                    break
                }
            } catch {
                if activeSubscriptionID != subscriptionID { break }
                await onUpdate(.disconnected(.transport(message: error.localizedDescription)))
            }
            if Task.isCancelled || activeSubscriptionID != subscriptionID { break }
            if Date().timeIntervalSince(connectedAt) > configuration.stableConnectionResetSeconds {
                backoff = configuration.initialBackoffSeconds
            }
            let jitter = Double.random(in: 0.0...(backoff * 0.3))
            let sleepSeconds = min(configuration.maxBackoffSeconds, backoff + jitter)
            try? await Task.sleep(for: .seconds(sleepSeconds))
            backoff = min(configuration.maxBackoffSeconds, backoff * 2.0)
        }
    }

    private func runOneStream(onUpdate: @escaping @Sendable (MxrStreamEvent) async -> Void) async throws {
        let currentGen = client.workspaceTracker.generation
        if currentGen != lastWorkspaceGeneration {
            lastCursor = nil
            lastWorkspaceGeneration = currentGen
        }
        var request = try await client.buildSSERequest(since: lastCursor)
        var (statusCode, headers, lines) = try await transport.openStream(for: request)
        if statusCode == 401,
           client.configuration.autoLocalToken,
           try await client.refreshLocalTokenForSSE(
               failingAuthorizationHeader: request.value(forHTTPHeaderField: "Authorization"),
               timeout: configuration.requestTimeoutSeconds
           ) {
            request = try await client.buildSSERequest(since: lastCursor)
            (statusCode, headers, lines) = try await transport.openStream(for: request)
        }
        guard (200...299).contains(statusCode) else {
            switch statusCode {
            case 401:
                throw MxrError.unauthorized(message: "Event stream authorization failed.")
            case 409:
                lastCursor = nil
                throw MxrError.workspaceConflict(message: "Event stream workspace changed.")
            case 426:
                throw MxrError.protocolMismatch(serverVersion: 0, requiredMin: MxrProtocol.minSupportedVersion)
            default:
                throw MxrError.server(
                    status: statusCode,
                    code: nil,
                    message: HTTPURLResponse.localizedString(forStatusCode: statusCode)
                )
            }
        }

        if let wsHeader = headers.first(where: { $0.key.lowercased() == MxrProtocol.workspaceHeader })?.value,
           let workspace = try? MxrWorkspaceIdentity.parseHeader(wsHeader) {
            if client.workspaceTracker.observe(workspace) {
                lastCursor = nil
                lastWorkspaceGeneration = client.workspaceTracker.generation
            }
            await onUpdate(.workspace(workspace))
        }

        await onUpdate(.connected)

        var parser = MxrSSEParser()
        let decoder = MxrJSON.makeDecoder()
        for try await line in lines {
            if Task.isCancelled { break }
            if let frame = parser.feedLine(line) {
                await dispatch(frame: frame, decoder: decoder, onUpdate: onUpdate)
            }
        }
    }

    private func dispatch(
        frame: MxrSSEFrame,
        decoder: JSONDecoder,
        onUpdate: @escaping @Sendable (MxrStreamEvent) async -> Void
    ) async {
        if let cursor = frame.id, !cursor.isEmpty {
            lastCursor = cursor
        }
        if frame.event == "reset" {
            struct ResetPayload: Decodable {
                let reason: String?
                let cursor: String?
            }
            let payload = frame.data.data(using: .utf8).flatMap { try? decoder.decode(ResetPayload.self, from: $0) }
            if let cursor = payload?.cursor, !cursor.isEmpty {
                lastCursor = cursor
            }
            await onUpdate(.resetRequired(cursor: lastCursor, reason: payload?.reason))
            return
        }
        if frame.event == "lagged" {
            struct LagPayload: Decodable { let skipped: UInt64? }
            let skipped = frame.data.data(using: .utf8)
                .flatMap { try? decoder.decode(LagPayload.self, from: $0) }?.skipped ?? 0
            await onUpdate(.lagged(skipped: skipped))
            return
        }
        guard let data = frame.data.data(using: .utf8) else { return }
        if let liveEvent = try? decoder.decode(MxrLiveEvent.self, from: data) {
            if liveEvent.event == "EventsLagged" {
                await onUpdate(.lagged(skipped: liveEvent.skipped ?? 0))
            } else {
                await onUpdate(.event(cursor: lastCursor, event: liveEvent))
            }
            return
        }
        let fallbackEvent = MxrLiveEvent(
            event: frame.event == "message" ? "Unknown" : frame.event,
            rawFields: ["raw": .string(frame.data)]
        )
        await onUpdate(.event(cursor: lastCursor, event: fallbackEvent))
    }
}
