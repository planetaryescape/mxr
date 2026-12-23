import Foundation
import Testing
@testable import Mxr

final class StubURLProtocol: URLProtocol {
    struct Reply: Sendable {
        let status: Int
        let body: String
    }

    private static let lock = NSLock()
    typealias Handler = @Sendable (URLRequest, Data) -> Reply

    nonisolated(unsafe) private static var replies: [String: Reply] = [:]
    nonisolated(unsafe) private static var handlers: [String: Handler] = [:]
    nonisolated(unsafe) private static var requests: [String: [URLRequest]] = [:]
    nonisolated(unsafe) private static var bodies: [String: [Data]] = [:]

    static func stub(host: String, _ reply: Reply) {
        lock.withLock { replies[host] = reply }
    }

    static func handle(host: String, _ handler: @escaping Handler) {
        lock.withLock { handlers[host] = handler }
    }

    static func sentBodies(host: String) -> [Data] {
        lock.withLock { bodies[host] ?? [] }
    }

    private static func body(of request: URLRequest) -> Data {
        if let data = request.httpBody { return data }
        guard let stream = request.httpBodyStream else { return Data() }
        stream.open()
        defer { stream.close() }
        var data = Data()
        var buffer = [UInt8](repeating: 0, count: 4096)
        while stream.hasBytesAvailable {
            let read = stream.read(&buffer, maxLength: buffer.count)
            guard read > 0 else { break }
            data.append(buffer, count: read)
        }
        return data
    }

    static func seen(host: String) -> [URLRequest] {
        lock.withLock { requests[host] ?? [] }
    }

    override class func canInit(with request: URLRequest) -> Bool { true }

    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        let host = request.url?.host ?? ""
        let body = Self.body(of: request)
        let reply = Self.lock.withLock { () -> Reply? in
            Self.requests[host, default: []].append(request)
            Self.bodies[host, default: []].append(body)
            return Self.handlers[host].map { $0(request, body) } ?? Self.replies[host]
        }
        guard let reply, let url = request.url,
              let response = HTTPURLResponse(url: url, statusCode: reply.status, httpVersion: "HTTP/1.1", headerFields: ["Content-Type": "application/json"]) else {
            client?.urlProtocol(self, didFailWithError: URLError(.cannotConnectToHost))
            return
        }
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Data(reply.body.utf8))
        client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}

struct PermissionResponseTests {
    private func client(host: String) -> MxrAPIClient {
        MxrAPIClient(
            credentials: MxrCredentials(serverURL: "https://\(host)", accessToken: "phone-1:secret", deviceName: "Test phone", clientID: "phone-1"),
            protocolClasses: [StubURLProtocol.self]
        )
    }

    private let grantBody = """
    {
      "error": "Remote operation `unwatch_cadence` needs a host-approved grant this connection lacks; grant it on the host with mxr serve clients grant phone-1 --allow-triage --confirm, or pair again with mxr connect <host> --allow-triage and approve it on the host",
      "code": "remote_grant_required",
      "details": {
        "operation": "unwatch_cadence",
        "missing_capabilities": ["mail_triage"],
        "client_id": "phone-1",
        "grant_command": "mxr serve clients grant phone-1 --allow-triage --confirm"
      }
    }
    """

    @Test func grantRequiredOnAWriteBecomesPermissionRequired() async throws {
        let host = "grant-write.mxr.test"
        StubURLProtocol.stub(host: host, .init(status: 403, body: grantBody))
        do {
            try await client(host: host).unwatchCadence(accountID: "acct-1", email: "pat@studio.example")
            Issue.record("The request should fail with a permission error")
        } catch MxrAPIError.permissionRequired(let permission) {
            #expect(permission.capability == "mail_triage")
            #expect(permission.grantCommand == "mxr serve clients grant phone-1 --allow-triage --confirm")
            #expect(permission.operation == "unwatch_cadence")
            #expect(permission.message.contains("host-approved grant"))
            #expect(permission.command(clientID: nil) == "mxr serve clients grant phone-1 --allow-triage --confirm")
        }
        let sent = StubURLProtocol.seen(host: host)
        #expect(sent.count == 1)
        #expect(sent.first?.httpMethod == "POST")
        #expect(sent.first?.url?.path == "/api/v1/platform/cadence/unwatch")
        #expect(sent.first?.value(forHTTPHeaderField: "Authorization") == "Bearer phone-1:secret")
    }

    @Test func grantRequiredOnAReadBecomesPermissionRequired() async throws {
        let host = "grant-read.mxr.test"
        StubURLProtocol.stub(host: host, .init(status: 403, body: """
        {"error": "Remote operation `remote_authority` needs a host-approved grant", "code": "remote_grant_required",
         "details": {"missing_capabilities": ["remote_admin"], "grant_command": "mxr serve clients grant phone-1 --allow-admin --confirm"}}
        """))
        await #expect(throws: MxrAPIError.permissionRequired(MxrPermissionRequired(
            capability: "remote_admin",
            grantCommand: "mxr serve clients grant phone-1 --allow-admin --confirm",
            message: "Remote operation `remote_authority` needs a host-approved grant"
        ))) {
            _ = try await client(host: host).fetchRemoteReady()
        }
    }

    @Test func otherForbiddenAnswersStayServerErrors() async throws {
        let host = "host-only.mxr.test"
        StubURLProtocol.stub(host: host, .init(status: 403, body: """
        {"error": "Remote operation `scan_deliveries` runs only on the host; run it on the host machine", "code": "remote_authority_denied"}
        """))
        do {
            try await client(host: host).unwatchCadence(accountID: nil, email: "pat@studio.example")
            Issue.record("The request should fail")
        } catch MxrAPIError.serverError(let status, let code, let message) {
            #expect(status == 403)
            #expect(code == "remote_authority_denied")
            #expect(message.contains("runs only on the host"))
            #expect(ModeLoadError(MxrAPIError.serverError(status: status, code: code, message: message), isOffline: false).kind == .hostOnly)
        }
    }
}
