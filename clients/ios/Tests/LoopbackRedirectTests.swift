import Foundation
import Testing
@testable import Mxr

struct LoopbackRedirectParsingTests {
    private func head(_ line: String) -> Data {
        Data("\(line)\r\nHost: 127.0.0.1:53111\r\nUser-Agent: Safari\r\n\r\n".utf8)
    }

    @Test func parsesTheGoogleRedirectAndDecodesTheCode() throws {
        let request = try #require(LoopbackRedirect.parseRequestHead(head("GET /?state=abc123&code=4%2F0AbCd-ef&scope=gmail HTTP/1.1")))
        #expect(request.method == "GET")
        #expect(request.path == "/")
        #expect(request.value("code") == "4/0AbCd-ef")
        #expect(request.value("state") == "abc123")
    }

    @Test func rejectsRequestsThatAreNotOriginFormHTTP() {
        #expect(LoopbackRedirect.parseRequestHead(head("GET http://evil.example/?code=x HTTP/1.1")) == nil)
        #expect(LoopbackRedirect.parseRequestHead(head("GET /?code=x")) == nil)
        #expect(LoopbackRedirect.parseRequestHead(head("GET /?code=x SPDY/3")) == nil)
        #expect(LoopbackRedirect.parseRequestHead(Data("no line ending".utf8)) == nil)
        let oversized = Data(("GET /?code=" + String(repeating: "a", count: LoopbackRedirect.maxRequestHeadBytes) + " HTTP/1.1\r\n\r\n").utf8)
        #expect(LoopbackRedirect.parseRequestHead(oversized) == nil)
    }

    @Test func detectsACompleteRequestHead() {
        #expect(LoopbackRedirect.headIsComplete(head("GET / HTTP/1.1")))
        #expect(!LoopbackRedirect.headIsComplete(Data("GET / HTTP/1.1\r\nHost: x\r\n".utf8)))
    }
}

struct LoopbackRedirectStateTests {
    private func request(_ target: String, method: String = "GET") throws -> LoopbackRedirect.Request {
        try #require(LoopbackRedirect.parseRequestHead(Data("\(method) \(target) HTTP/1.1\r\n\r\n".utf8)))
    }

    @Test func aMatchingStateWithACodeFinishes() throws {
        let reply = LoopbackRedirect.reply(to: try request("/?state=expected-state&code=the-code"), expectedState: "expected-state")
        #expect(reply == .finished(.code(code: "the-code", state: "expected-state")))
    }

    @Test func aWrongOrMissingStateIsIgnoredSoTheRealRedirectCanStillArrive() throws {
        #expect(LoopbackRedirect.reply(to: try request("/?state=forged-state!&code=c"), expectedState: "expected-state") == .ignored(status: 400))
        #expect(LoopbackRedirect.reply(to: try request("/?code=c"), expectedState: "expected-state") == .ignored(status: 400))
        #expect(LoopbackRedirect.reply(to: try request("/?state=expected-statf&code=c"), expectedState: "expected-state") == .ignored(status: 400))
    }

    @Test func aDeniedConsentWithTheRightStateFinishesAsDenied() throws {
        let reply = LoopbackRedirect.reply(to: try request("/?error=access_denied&state=expected-state"), expectedState: "expected-state")
        #expect(reply == .finished(.denied(reason: "access_denied")))
        #expect(LoopbackRedirect.reply(to: try request("/?error=access_denied&state=other"), expectedState: "expected-state") == .ignored(status: 400))
    }

    @Test func otherPathsMethodsAndEmptyCodesAreIgnored() throws {
        #expect(LoopbackRedirect.reply(to: try request("/favicon.ico"), expectedState: "s") == .ignored(status: 404))
        #expect(LoopbackRedirect.reply(to: try request("/?state=s&code=c", method: "POST"), expectedState: "s") == .ignored(status: 404))
        #expect(LoopbackRedirect.reply(to: try request("/?state=s&code="), expectedState: "s") == .ignored(status: 400))
    }

    @Test func stateComparisonNeedsAnExactNonEmptyMatch() {
        #expect(LoopbackRedirect.statesMatch("abc", "abc"))
        #expect(!LoopbackRedirect.statesMatch("abc", "abd"))
        #expect(!LoopbackRedirect.statesMatch("abcd", "abc"))
        #expect(!LoopbackRedirect.statesMatch("", ""))
    }

    @Test func expectedStateComesOnlyFromAnAuthURLThatReturnsToThisPhonesPort() throws {
        let good = try #require(URL(string: "https://accounts.google.com/o/oauth2/auth?client_id=c&redirect_uri=http%3A%2F%2F127.0.0.1%3A53111&state=st&code_challenge=x&code_challenge_method=S256"))
        #expect(LoopbackRedirect.expectedState(authURL: good, port: 53111) == "st")
        #expect(LoopbackRedirect.expectedState(authURL: good, port: 53112) == nil)
        let daemonLoopback = try #require(URL(string: "https://accounts.google.com/o/oauth2/auth?client_id=c&redirect_uri=http%3A%2F%2Flocalhost%3A53111&response_type=code"))
        #expect(LoopbackRedirect.expectedState(authURL: daemonLoopback, port: 53111) == nil)
        let noPKCE = try #require(URL(string: "https://accounts.google.com/o/oauth2/auth?redirect_uri=http%3A%2F%2F127.0.0.1%3A53111&state=st"))
        #expect(LoopbackRedirect.expectedState(authURL: noPKCE, port: 53111) == nil)
        let plainHTTP = try #require(URL(string: "http://accounts.google.com/o/oauth2/auth?redirect_uri=http%3A%2F%2F127.0.0.1%3A53111&state=st&code_challenge_method=S256"))
        #expect(LoopbackRedirect.expectedState(authURL: plainHTTP, port: 53111) == nil)
    }

    @Test func responsesCarryAStatusLineAndExactLength() throws {
        let data = LoopbackRedirect.response(for: .finished(.code(code: "c", state: "s")))
        let text = try #require(String(data: data, encoding: .utf8))
        #expect(text.hasPrefix("HTTP/1.1 200 OK\r\n"))
        let parts = text.components(separatedBy: "\r\n\r\n")
        #expect(parts.count == 2)
        #expect(text.contains("Content-Length: \(Data(parts[1].utf8).count)\r\n"))
        #expect(!text.contains("\u{2014}"))
        let ignored = try #require(String(data: LoopbackRedirect.response(for: .ignored(status: 404)), encoding: .utf8))
        #expect(ignored.hasPrefix("HTTP/1.1 404 Not Found\r\n"))
    }
}

struct LoopbackRedirectListenerTests {
    private func get(_ port: UInt16, _ query: String) async throws -> Int {
        let url = try #require(URL(string: "http://127.0.0.1:\(port)/\(query)"))
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 5
        let (_, response) = try await URLSession(configuration: config).data(from: url)
        return (response as? HTTPURLResponse)?.statusCode ?? 0
    }

    @Test func capturesTheRedirectOnALoopbackPortAndIgnoresStrayRequests() async throws {
        let listener = LoopbackRedirectListener()
        let port = try await listener.start()
        #expect(port > 0)
        let waiting = Task { try await listener.waitForRedirect(expectedState: "expected-state", timeout: 10) }
        try await Task.sleep(for: .milliseconds(100))
        #expect(try await get(port, "favicon.ico") == 404)
        #expect(try await get(port, "?state=wrong-state&code=forged") == 400)
        #expect(try await get(port, "?state=expected-state&code=4%2Fgood") == 200)
        let outcome = try await waiting.value
        #expect(outcome == .code(code: "4/good", state: "expected-state"))
    }

    @Test func timesOutWhenGoogleNeverRedirects() async throws {
        let listener = LoopbackRedirectListener()
        _ = try await listener.start()
        await #expect(throws: LoopbackRedirectError.timedOut) {
            try await listener.waitForRedirect(expectedState: "s", timeout: 1)
        }
    }

    @Test func stoppingEndsTheWait() async throws {
        let listener = LoopbackRedirectListener()
        _ = try await listener.start()
        let waiting = Task { try await listener.waitForRedirect(expectedState: "s", timeout: 30) }
        try await Task.sleep(for: .milliseconds(100))
        listener.stop()
        await #expect(throws: LoopbackRedirectError.stopped) {
            try await waiting.value
        }
    }
}

struct GmailAccountConfigTests {
    @Test func matchesTheWebAppsGmailConfig() throws {
        let config = MxrAccountConfigInput.gmail(email: "a.b@example.com", isDefault: true)
        #expect(config.key == "gmail-a.b@example.com")
        #expect(config.isGmail)
        #expect(config.sync?["token_ref"]?.stringValue == "gmail-a%2Eb%40example%2Ecom")
        #expect(config.sync?["credential_source"]?.stringValue == "bundled")
        #expect(config.send?["type"]?.stringValue == "gmail")
        #expect(!MxrAccountConfigInput.outlook(email: "a@example.com", work: false, isDefault: false).isGmail)
    }
}
