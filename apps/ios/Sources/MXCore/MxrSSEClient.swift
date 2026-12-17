import Foundation

public enum MxrStreamUpdate: Sendable {
    case connected
    case event(cursor: String?, event: MxrDaemonEvent)
    case resetRequired
    case disconnected(Error?)
}

public actor MxrSSEClient {
    private let apiClient: MxrAPIClient
    private var lastCursor: String?
    private var streamTask: Task<Void, Never>?
    private let session: URLSession

    public init(apiClient: MxrAPIClient) {
        self.apiClient = apiClient
        let config = URLSessionConfiguration.default
        config.timeoutIntervalForRequest = 75
        config.timeoutIntervalForResource = 0
        config.httpCookieAcceptPolicy = .never
        config.httpShouldSetCookies = false
        self.session = URLSession(configuration: config)
    }

    public func currentCursor() -> String? {
        lastCursor
    }

    public func start(onUpdate: @escaping @Sendable (MxrStreamUpdate) async -> Void) {
        stop()
        streamTask = Task { [weak self] in
            guard let self else { return }
            var backoff: Double = 0.5
            while !Task.isCancelled {
                let connectedAt = Date()
                do {
                    try await self.runOneStream(onUpdate: onUpdate)
                } catch is CancellationError {
                    break
                } catch {
                    await onUpdate(.disconnected(error))
                }
                if Task.isCancelled { break }
                if Date().timeIntervalSince(connectedAt) > 5.0 {
                    backoff = 0.5
                }
                let jitter = Double.random(in: 0.0...(backoff * 0.3))
                let sleepSecs = min(30.0, backoff + jitter)
                try? await Task.sleep(for: .seconds(sleepSecs))
                backoff = min(30.0, backoff * 2.0)
            }
        }
    }

    public func stop() {
        streamTask?.cancel()
        streamTask = nil
    }

    private func runOneStream(onUpdate: @escaping @Sendable (MxrStreamUpdate) async -> Void) async throws {
        let request = try await apiClient.buildSSERequest(since: lastCursor)
        let (bytes, response) = try await session.bytes(for: request)
        guard let http = response as? HTTPURLResponse, (200...299).contains(http.statusCode) else {
            throw MxrAPIError.unreachable("event stream")
        }
        await onUpdate(.connected)

        var currentEventName = "message"
        var currentID: String?
        var dataLines: [String] = []
        let decoder = MxrJSON.makeDecoder()

        for try await line in bytes.lines {
            if Task.isCancelled { break }
            if line.isEmpty {
                if !dataLines.isEmpty {
                    let payload = dataLines.joined(separator: "\n")
                    if let cid = currentID, !cid.isEmpty {
                        lastCursor = cid
                    }
                    if currentEventName == "reset" {
                        await onUpdate(.resetRequired)
                    } else if let data = payload.data(using: .utf8),
                              let event = try? decoder.decode(MxrDaemonEvent.self, from: data) {
                        await onUpdate(.event(cursor: lastCursor, event: event))
                    }
                }
                currentEventName = "message"
                currentID = nil
                dataLines.removeAll(keepingCapacity: true)
                continue
            }
            if line.hasPrefix(":") { continue }
            if line.hasPrefix("event:") {
                currentEventName = line.dropFirst(6).trimmingCharacters(in: .whitespaces)
            } else if line.hasPrefix("id:") {
                currentID = line.dropFirst(3).trimmingCharacters(in: .whitespaces)
            } else if line.hasPrefix("data:") {
                var value = String(line.dropFirst(5))
                if value.hasPrefix(" ") { value.removeFirst() }
                dataLines.append(value)
            }
        }
    }
}
