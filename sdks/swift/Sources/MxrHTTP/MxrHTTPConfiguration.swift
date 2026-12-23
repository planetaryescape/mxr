import Foundation
import MxrCore

public struct MxrHTTPConfiguration: @unchecked Sendable {
    public var requestTimeout: TimeInterval
    public var resourceTimeout: TimeInterval
    public var maxReadRetries: Int
    public var retryBaseDelay: TimeInterval
    public var maxRetryDelay: TimeInterval
    public var enforceWorkspace: Bool
    public var autoLocalToken: Bool
    public var selectionStatePath: String?
    public var expectedSelectionState: MxrSavedConnectionState?
    public var protocolClasses: [AnyClass]?

    public init(
        requestTimeout: TimeInterval = 20,
        resourceTimeout: TimeInterval = 60,
        maxReadRetries: Int = 2,
        retryBaseDelay: TimeInterval = 0.25,
        maxRetryDelay: TimeInterval = 4.0,
        enforceWorkspace: Bool = false,
        autoLocalToken: Bool = false,
        selectionStatePath: String? = nil,
        expectedSelectionState: MxrSavedConnectionState? = nil,
        protocolClasses: [AnyClass]? = nil
    ) {
        self.requestTimeout = requestTimeout
        self.resourceTimeout = resourceTimeout
        self.maxReadRetries = max(0, maxReadRetries)
        self.retryBaseDelay = max(0, retryBaseDelay)
        self.maxRetryDelay = max(retryBaseDelay, maxRetryDelay)
        self.enforceWorkspace = enforceWorkspace
        self.autoLocalToken = autoLocalToken
        self.selectionStatePath = selectionStatePath
        self.expectedSelectionState = expectedSelectionState
        self.protocolClasses = protocolClasses
    }
}

public final class MxrURLSessionTransport: MxrHTTPTransport, @unchecked Sendable {
    public let session: URLSession

    public init(configuration: MxrHTTPConfiguration = MxrHTTPConfiguration()) {
        let sessionConfig = URLSessionConfiguration.default
        if let protocolClasses = configuration.protocolClasses {
            sessionConfig.protocolClasses = protocolClasses
        }
        sessionConfig.timeoutIntervalForRequest = configuration.requestTimeout
        sessionConfig.timeoutIntervalForResource = configuration.resourceTimeout
        sessionConfig.httpCookieAcceptPolicy = .never
        sessionConfig.httpShouldSetCookies = false
        self.session = URLSession(configuration: sessionConfig)
    }

    public init(session: URLSession) {
        self.session = session
    }

    public func send(_ request: MxrHTTPRequest) async throws -> MxrHTTPResponse {
        var urlRequest = URLRequest(url: request.url)
        urlRequest.httpMethod = request.method.rawValue
        for (key, value) in request.headers {
            urlRequest.setValue(value, forHTTPHeaderField: key)
        }
        urlRequest.httpBody = request.body
        if let timeout = request.timeout {
            urlRequest.timeoutInterval = timeout
        }

        let host = request.url.host ?? request.url.absoluteString
        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await session.data(for: urlRequest)
        } catch is CancellationError {
            throw MxrError.cancelled
        } catch let error as URLError {
            switch error.code {
            case .cancelled:
                throw MxrError.cancelled
            case .timedOut:
                throw MxrError.timeout(seconds: request.timeout ?? session.configuration.timeoutIntervalForRequest)
            default:
                throw MxrError.unreachable(host: host, detail: error.localizedDescription)
            }
        } catch {
            throw MxrError.unreachable(host: host, detail: error.localizedDescription)
        }

        guard let http = response as? HTTPURLResponse else {
            throw MxrError.unreachable(host: host, detail: "Invalid HTTP response.")
        }

        var normalizedHeaders: [String: String] = [:]
        for (rawKey, rawValue) in http.allHeaderFields {
            normalizedHeaders[String(describing: rawKey)] = String(describing: rawValue)
        }
        return MxrHTTPResponse(statusCode: http.statusCode, headers: normalizedHeaders, data: data)
    }
}

public enum MxrRetryAfterParser {
    public static func parseSeconds(_ raw: String?, now: Date = Date()) -> Double? {
        guard let raw else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        if let integer = Double(trimmed), integer >= 0, integer.isFinite {
            return integer
        }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(secondsFromGMT: 0)
        formatter.dateFormat = "EEE',' dd MMM yyyy HH':'mm':'ss z"
        if let date = formatter.date(from: trimmed) {
            return max(0, date.timeIntervalSince(now))
        }
        return nil
    }
}
