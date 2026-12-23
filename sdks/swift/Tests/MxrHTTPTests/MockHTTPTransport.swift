import Foundation
import MxrCore
import MxrHTTP
import os

final class ScriptedHTTPTransport: MxrHTTPTransport, @unchecked Sendable {
    typealias Handler = @Sendable (MxrHTTPRequest, Int) async throws -> MxrHTTPResponse

    private struct State {
        var requests: [MxrHTTPRequest] = []
        var handler: Handler
    }

    private let state: OSAllocatedUnfairLock<State>

    init(handler: @escaping Handler) {
        self.state = OSAllocatedUnfairLock(initialState: State(handler: handler))
    }

    var recordedRequests: [MxrHTTPRequest] {
        state.withLock { $0.requests }
    }

    func send(_ request: MxrHTTPRequest) async throws -> MxrHTTPResponse {
        let (attempt, handler) = state.withLock { state -> (Int, Handler) in
            state.requests.append(request)
            return (state.requests.count, state.handler)
        }
        return try await handler(request, attempt)
    }
}

final class ScriptedSSETransport: MxrSSELineTransport, @unchecked Sendable {
    typealias Handler = @Sendable (URLRequest, Int) async throws -> (
        statusCode: Int,
        headers: [String: String],
        lines: AsyncThrowingStream<String, Error>
    )

    private struct State {
        var requests: [URLRequest] = []
        var handler: Handler
    }

    private let state: OSAllocatedUnfairLock<State>

    init(handler: @escaping Handler) {
        self.state = OSAllocatedUnfairLock(initialState: State(handler: handler))
    }

    var recordedRequests: [URLRequest] {
        state.withLock { $0.requests }
    }

    func openStream(for request: URLRequest) async throws -> (
        statusCode: Int,
        headers: [String: String],
        lines: AsyncThrowingStream<String, Error>
    ) {
        let (attempt, handler) = state.withLock { state -> (Int, Handler) in
            state.requests.append(request)
            return (state.requests.count, state.handler)
        }
        return try await handler(request, attempt)
    }
}
