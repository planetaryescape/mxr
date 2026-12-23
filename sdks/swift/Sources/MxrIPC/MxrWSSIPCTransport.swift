import Foundation
import MxrCore
import os

public final class MxrWSSIPCTransport: MxrIPCFrameTransport, @unchecked Sendable {
    public let origin: String
    public var description: String { origin }
    public var authToken: String? { nil }
    public var pipelinesDeclaration: Bool { pipeliningState.withLock { $0 } }

    private let session: URLSession
    private let task: URLSessionWebSocketTask
    private let decoderState: OSAllocatedUnfairLock<MxrIPCFrameDecoder>
    private let pipeliningState: OSAllocatedUnfairLock<Bool>
    private let delegate: UpgradeDelegate

    private init(
        origin: String,
        session: URLSession,
        task: URLSessionWebSocketTask,
        delegate: UpgradeDelegate,
        pipelinesDeclaration: Bool
    ) {
        self.origin = origin
        self.session = session
        self.task = task
        self.delegate = delegate
        self.decoderState = OSAllocatedUnfairLock(initialState: MxrIPCFrameDecoder())
        self.pipeliningState = OSAllocatedUnfairLock(initialState: pipelinesDeclaration)
    }

    public static func validateEndpointURL(
        origin rawOrigin: String,
        allowInsecureLoopback: Bool = false
    ) throws -> (normalizedOrigin: String, websocketURL: URL) {
        let trimmed = rawOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let components = URLComponents(string: trimmed),
              let scheme = components.scheme?.lowercased(),
              let host = components.host,
              !host.isEmpty,
              components.user == nil,
              components.password == nil,
              components.query == nil,
              components.fragment == nil,
              (components.path.isEmpty || components.path == "/") else {
            throw MxrError.invalidURL
        }

        let isLoopback = host == "127.0.0.1" || host == "localhost" || host == "::1"
        let wsScheme: String
        let normalizedScheme: String
        switch scheme {
        case "https", "wss":
            wsScheme = "wss"
            normalizedScheme = "https"
        case "http", "ws":
            guard allowInsecureLoopback && isLoopback else {
                throw MxrError.invalidURL
            }
            wsScheme = "ws"
            normalizedScheme = "http"
        default:
            throw MxrError.invalidURL
        }

        var originComponents = URLComponents()
        originComponents.scheme = normalizedScheme
        originComponents.host = host
        originComponents.port = components.port
        guard let normalizedOrigin = originComponents.url?.absoluteString else {
            throw MxrError.invalidURL
        }

        var wsComponents = URLComponents()
        wsComponents.scheme = wsScheme
        wsComponents.host = host
        wsComponents.port = components.port
        wsComponents.path = "/api/v1/remote/ipc"
        guard let websocketURL = wsComponents.url else {
            throw MxrError.invalidURL
        }
        return (normalizedOrigin, websocketURL)
    }

    public static func connect(
        origin: String,
        clientID: String,
        secret: String,
        allowInsecureLoopback: Bool = false,
        timeout: TimeInterval = 15
    ) async throws -> MxrWSSIPCTransport {
        let (normalizedOrigin, websocketURL) = try validateEndpointURL(
            origin: origin,
            allowInsecureLoopback: allowInsecureLoopback
        )
        guard !clientID.isEmpty, !secret.isEmpty else {
            throw MxrError.unauthorized(message: "Paired remote client ID or secret is missing.")
        }

        let delegate = UpgradeDelegate()
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = timeout
        config.timeoutIntervalForResource = 0
        config.httpCookieAcceptPolicy = .never
        config.httpShouldSetCookies = false

        let session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
        var request = URLRequest(url: websocketURL)
        request.setValue("Bearer \(clientID):\(secret)", forHTTPHeaderField: "Authorization")
        request.timeoutInterval = timeout

        let task = session.webSocketTask(with: request)
        task.maximumMessageSize = MxrProtocol.maxFrameBytes + MxrIPCFraming.headerByteCount
        task.resume()

        do {
            let pipelines = try await delegate.waitForOpen(
                task: task,
                timeoutSeconds: timeout,
                host: normalizedOrigin
            )
            return MxrWSSIPCTransport(
                origin: normalizedOrigin,
                session: session,
                task: task,
                delegate: delegate,
                pipelinesDeclaration: pipelines
            )
        } catch {
            task.cancel(with: .goingAway, reason: nil)
            session.invalidateAndCancel()
            throw error
        }
    }

    public func sendFrame(_ payload: Data) async throws {
        let encoded = try MxrIPCFraming.encodeFrame(payload)
        do {
            try await task.send(.data(encoded))
        } catch is CancellationError {
            throw MxrError.cancelled
        } catch {
            throw MxrError.transport(message: "Remote WSS IPC send failed: \(error.localizedDescription)")
        }
    }

    public func receiveFrame() async throws -> Data {
        while true {
            if let buffered = try popFrame() {
                return buffered
            }
            let message: URLSessionWebSocketTask.Message
            do {
                message = try await task.receive()
            } catch is CancellationError {
                throw MxrError.cancelled
            } catch {
                throw MxrError.transport(message: "Remote WSS IPC receive failed: \(error.localizedDescription)")
            }
            switch message {
            case .data(let data):
                decoderState.withLock { $0.append(data) }
            case .string:
                throw MxrError.framing(message: "Unexpected text WebSocket frame on binary IPC transport.")
            @unknown default:
                throw MxrError.framing(message: "Unsupported WebSocket frame on IPC transport.")
            }
        }
    }

    public func close() async {
        task.cancel(with: .normalClosure, reason: nil)
        session.invalidateAndCancel()
    }

    private func popFrame() throws -> Data? {
        try decoderState.withLock { decoder in
            try decoder.nextFrame()
        }
    }
}

private final class UpgradeDelegate: NSObject, URLSessionWebSocketDelegate, URLSessionTaskDelegate, @unchecked Sendable {
    private struct State {
        var settled = false
        var result: Result<Bool, Error>?
        var continuation: CheckedContinuation<Bool, Error>?
    }

    private let state = OSAllocatedUnfairLock(initialState: State())

    func waitForOpen(
        task: URLSessionWebSocketTask,
        timeoutSeconds: TimeInterval,
        host: String
    ) async throws -> Bool {
        try await withTaskCancellationHandler {
            try await withThrowingTaskGroup(of: Bool.self) { group in
                group.addTask {
                    try await withCheckedThrowingContinuation { continuation in
                        let immediate: Result<Bool, Error>? = self.state.withLock { state in
                            if let existing = state.result {
                                return existing
                            }
                            state.continuation = continuation
                            return nil
                        }
                        if let immediate {
                            continuation.resume(with: immediate)
                        }
                    }
                }
                group.addTask {
                    try await Task.sleep(for: .seconds(timeoutSeconds))
                    task.cancel(with: .goingAway, reason: nil)
                    self.settle(.failure(MxrError.timeout(seconds: timeoutSeconds)))
                    throw MxrError.timeout(seconds: timeoutSeconds)
                }
                guard let first = try await group.next() else {
                    throw MxrError.unreachable(host: host)
                }
                group.cancelAll()
                return first
            }
        } onCancel: {
            task.cancel(with: .goingAway, reason: nil)
            self.settle(.failure(MxrError.cancelled))
        }
    }

    func urlSession(
        _ session: URLSession,
        webSocketTask: URLSessionWebSocketTask,
        didOpenWithProtocol protocol: String?
    ) {
        let http = webSocketTask.response as? HTTPURLResponse
        let pipelines = http?.value(forHTTPHeaderField: MxrProtocol.declarationPipeliningHeader) != nil
        settle(.success(pipelines))
    }

    func urlSession(
        _ session: URLSession,
        webSocketTask: URLSessionWebSocketTask,
        didCloseWith closeCode: URLSessionWebSocketTask.CloseCode,
        reason: Data?
    ) {
        settle(.failure(MxrError.transport(message: "Remote IPC WebSocket closed (\(closeCode.rawValue)).")))
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didCompleteWithError error: Error?
    ) {
        if let http = task.response as? HTTPURLResponse {
            if http.statusCode == 401 {
                settle(.failure(MxrError.unauthorized(message: "Remote IPC authentication failed.")))
                return
            }
            if http.statusCode == 403 {
                settle(.failure(MxrError.unauthorized(message: "Remote IPC rejected the connection.")))
                return
            }
            if http.statusCode == 426 {
                settle(.failure(MxrError.protocolMismatch(
                    serverVersion: 0,
                    requiredMin: MxrProtocol.minSupportedVersion
                )))
                return
            }
        }
        if let error {
            settle(.failure(MxrError.unreachable(
                host: task.originalRequest?.url?.host ?? "remote",
                detail: error.localizedDescription
            )))
        } else {
            settle(.failure(MxrError.transport(message: "Remote IPC WebSocket ended before upgrade completed.")))
        }
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }

    private func settle(_ result: Result<Bool, Error>) {
        let continuation: CheckedContinuation<Bool, Error>? = state.withLock { state in
            guard !state.settled else { return nil }
            state.settled = true
            state.result = result
            let waiting = state.continuation
            state.continuation = nil
            return waiting
        }
        continuation?.resume(with: result)
    }
}
