import Foundation

public enum MxrHTTPMethod: String, Sendable, Equatable {
    case get = "GET"
    case head = "HEAD"
    case post = "POST"
    case put = "PUT"
    case patch = "PATCH"
    case delete = "DELETE"

    public var isSafeRead: Bool {
        self == .get || self == .head
    }
}

public struct MxrHTTPRequest: Sendable, Equatable {
    public let method: MxrHTTPMethod
    public let url: URL
    public var headers: [String: String]
    public var body: Data?
    public var timeout: TimeInterval?

    public init(
        method: MxrHTTPMethod,
        url: URL,
        headers: [String: String] = [:],
        body: Data? = nil,
        timeout: TimeInterval? = nil
    ) {
        self.method = method
        self.url = url
        self.headers = headers
        self.body = body
        self.timeout = timeout
    }
}

public struct MxrHTTPResponse: Sendable, Equatable {
    public let statusCode: Int
    public let headers: [String: String]
    public let data: Data

    public init(statusCode: Int, headers: [String: String] = [:], data: Data = Data()) {
        self.statusCode = statusCode
        self.headers = headers
        self.data = data
    }

    public func headerValue(for name: String) -> String? {
        let lower = name.lowercased()
        for (key, value) in headers {
            if key.lowercased() == lower {
                return value
            }
        }
        return nil
    }
}

public protocol MxrHTTPTransport: Sendable {
    func send(_ request: MxrHTTPRequest) async throws -> MxrHTTPResponse
}

public protocol MxrIPCFrameTransport: Sendable {
    var description: String { get }
    var authToken: String? { get }
    var pipelinesDeclaration: Bool { get }
    func sendFrame(_ payload: Data) async throws
    func receiveFrame() async throws -> Data
    func close() async
}
