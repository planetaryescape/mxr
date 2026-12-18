import Foundation
import Network

public enum LoopbackRedirectError: Error, Equatable, Sendable {
    case couldNotListen(String)
    case stopped
    case timedOut
}

public final class LoopbackRedirectListener: @unchecked Sendable {
    private let queue = DispatchQueue(label: "mxr.loopback-redirect")
    private var listener: NWListener?
    private var port: NWEndpoint.Port?
    private var expectedState: String?
    private var startContinuation: CheckedContinuation<UInt16, Error>?
    private var redirectContinuation: CheckedContinuation<LoopbackRedirect.Outcome, Error>?
    private var timeout: DispatchWorkItem?
    private var restarted = false
    private var finished = false

    public init() {}

    public func start() async throws -> UInt16 {
        try await withCheckedThrowingContinuation { continuation in
            queue.async {
                guard !self.finished else {
                    continuation.resume(throwing: LoopbackRedirectError.stopped)
                    return
                }
                self.startContinuation = continuation
                self.listen(on: .any)
            }
        }
    }

    public func waitForRedirect(expectedState: String, timeout seconds: TimeInterval) async throws -> LoopbackRedirect.Outcome {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                queue.async {
                    guard !self.finished else {
                        continuation.resume(throwing: LoopbackRedirectError.stopped)
                        return
                    }
                    self.expectedState = expectedState
                    self.redirectContinuation = continuation
                    let item = DispatchWorkItem {
                        self.finish(.failure(LoopbackRedirectError.timedOut))
                    }
                    self.timeout = item
                    self.queue.asyncAfter(deadline: .now() + max(seconds, 1), execute: item)
                }
            }
        } onCancel: {
            self.stop()
        }
    }

    public func stop() {
        queue.async {
            self.finish(.failure(LoopbackRedirectError.stopped))
        }
    }

    private func listen(on requested: NWEndpoint.Port) {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: requested)
        parameters.allowLocalEndpointReuse = true
        let listener: NWListener
        do {
            listener = try NWListener(using: parameters)
        } catch {
            failToListen(error)
            return
        }
        self.listener = listener
        listener.stateUpdateHandler = { [weak self, weak listener] state in
            guard let self, let listener, self.listener === listener else { return }
            self.handle(state, of: listener)
        }
        listener.newConnectionHandler = { [weak self] connection in
            self?.accept(connection)
        }
        listener.start(queue: queue)
    }

    private func handle(_ state: NWListener.State, of listener: NWListener) {
        switch state {
        case .ready:
            guard let bound = listener.port else {
                failToListen(LoopbackRedirectError.couldNotListen("No port"))
                return
            }
            port = bound
            startContinuation?.resume(returning: bound.rawValue)
            startContinuation = nil
        case .failed(let error):
            listener.cancel()
            self.listener = nil
            if startContinuation == nil, !restarted, !finished, let port {
                restarted = true
                listen(on: port)
            } else {
                failToListen(error)
            }
        default:
            break
        }
    }

    private func failToListen(_ error: Error) {
        let failure = LoopbackRedirectError.couldNotListen(String(describing: error))
        if let startContinuation {
            self.startContinuation = nil
            startContinuation.resume(throwing: failure)
        }
        finish(.failure(failure))
    }

    private func accept(_ connection: NWConnection) {
        connection.start(queue: queue)
        receive(on: connection, buffer: Data())
    }

    private func receive(on connection: NWConnection, buffer: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: LoopbackRedirect.maxRequestHeadBytes) { [weak self] data, _, isComplete, error in
            guard let self else {
                connection.cancel()
                return
            }
            var next = buffer
            if let data { next.append(data) }
            if LoopbackRedirect.headIsComplete(next) {
                self.respond(to: next, on: connection)
            } else if error != nil || isComplete || next.count > LoopbackRedirect.maxRequestHeadBytes {
                self.send(.ignored(status: 400), on: connection)
            } else {
                self.receive(on: connection, buffer: next)
            }
        }
    }

    private func respond(to head: Data, on connection: NWConnection) {
        guard let request = LoopbackRedirect.parseRequestHead(head) else {
            send(.ignored(status: 400), on: connection)
            return
        }
        guard let expectedState, !finished else {
            send(.ignored(status: 404), on: connection)
            return
        }
        let reply = LoopbackRedirect.reply(to: request, expectedState: expectedState)
        send(reply, on: connection)
        if case .finished(let outcome) = reply {
            finish(.success(outcome))
        }
    }

    private func send(_ reply: LoopbackRedirect.Reply, on connection: NWConnection) {
        connection.send(
            content: LoopbackRedirect.response(for: reply),
            contentContext: .finalMessage,
            isComplete: true,
            completion: .contentProcessed { _ in
                connection.cancel()
            }
        )
    }

    private func finish(_ result: Result<LoopbackRedirect.Outcome, Error>) {
        guard !finished else { return }
        finished = true
        timeout?.cancel()
        timeout = nil
        if let redirectContinuation {
            self.redirectContinuation = nil
            redirectContinuation.resume(with: result)
        }
        if let startContinuation {
            self.startContinuation = nil
            startContinuation.resume(throwing: LoopbackRedirectError.stopped)
        }
        listener?.cancel()
        listener = nil
    }
}
