import Foundation
import Testing
@testable import Mxr

struct APIPathEncodingTests {
    private static let awkwardID = "a b%/c é"
    private static let encodedID = "a%20b%25%2Fc%20%C3%A9"

    private func client(host: String) -> MxrAPIClient {
        StubURLProtocol.stub(host: host, .init(status: 200, body: "{}"))
        return MxrAPIClient(
            credentials: MxrCredentials(serverURL: "https://\(host)", accessToken: "phone-1:secret", deviceName: "Test phone", clientID: "phone-1"),
            protocolClasses: [StubURLProtocol.self]
        )
    }

    private func sentURL(host: String) -> String? {
        StubURLProtocol.seen(host: host).last?.url?.absoluteString
    }

    @Test(arguments: [
        ("space here", "space%20here"),
        ("100%", "100%25"),
        ("a%2Fb", "a%252Fb"),
        ("left/right", "left%2Fright"),
        ("café ☕", "caf%C3%A9%20%E2%98%95"),
        ("q?x#y", "q%3Fx%23y")
    ])
    func buildURLEncodesEachSegmentOnce(raw: String, encoded: String) throws {
        let base = try MxrAPIClient.normalizeBaseURL("https://mxr.test")
        let url = try MxrAPIClient.buildURL(base: base, pathSegments: ["api", "v1", "mail", "deliveries", raw, "resolve"])
        #expect(url.absoluteString == "https://mxr.test/api/v1/mail/deliveries/\(encoded)/resolve")
    }

    @Test func postsEncodeTheIDOnce() async {
        let host = "paths-post.mxr.test"
        let api = client(host: host)
        _ = try? await api.resolveDelivery(id: Self.awkwardID)
        #expect(sentURL(host: host) == "https://\(host)/api/v1/mail/deliveries/\(Self.encodedID)/resolve")
        _ = try? await api.approvePairing(id: Self.awkwardID, dryRun: true)
        #expect(sentURL(host: host) == "https://\(host)/api/v1/remote/admin/pairings/\(Self.encodedID)/approve")
        _ = try? await api.resolveCommitment(id: Self.awkwardID)
        #expect(sentURL(host: host) == "https://\(host)/api/v1/mail/commitments/\(Self.encodedID)/resolve")
        _ = try? await api.disableAccount(key: Self.awkwardID)
        #expect(sentURL(host: host) == "https://\(host)/api/v1/platform/accounts/\(Self.encodedID)/disable")
        _ = try? await api.markModeDone(mode: "reading", threadIDs: ["t1"])
        #expect(sentURL(host: host) == "https://\(host)/api/v1/mail/modes/reading/done")
        #expect(StubURLProtocol.seen(host: host).allSatisfy { $0.httpMethod == "POST" })
    }

    @Test func deletesEncodeTheIDOnceAndKeepTheQuery() async {
        let host = "paths-delete.mxr.test"
        let api = client(host: host)
        _ = try? await api.removePasskey(id: Self.awkwardID)
        #expect(sentURL(host: host) == "https://\(host)/api/v1/remote/admin/passkeys/\(Self.encodedID)")
        _ = try? await api.deleteSignature(name: Self.awkwardID)
        #expect(sentURL(host: host) == "https://\(host)/api/v1/mail/signatures/\(Self.encodedID)")
        _ = try? await api.removeAccount(key: Self.awkwardID, purgeLocalData: false, dryRun: true)
        #expect(sentURL(host: host) == "https://\(host)/api/v1/platform/accounts/\(Self.encodedID)?purge_local_data=false&dry_run=true")
        #expect(StubURLProtocol.seen(host: host).allSatisfy { $0.httpMethod == "DELETE" })
    }

    @Test func getsEncodeTheIDOnce() async {
        let host = "paths-get.mxr.test"
        let api = client(host: host)
        _ = try? await api.fetchAskConversation(id: Self.awkwardID)
        #expect(sentURL(host: host) == "https://\(host)/api/v1/mail/assistant/conversations/\(Self.encodedID)")
        _ = try? await api.fetchAuthSession(id: Self.awkwardID)
        #expect(sentURL(host: host) == "https://\(host)/api/v1/platform/auth/sessions/\(Self.encodedID)")
        _ = try? await api.fetchInlineImage(messageID: Self.awkwardID, source: "cid:logo")
        #expect(sentURL(host: host) == "https://\(host)/api/v1/mail/messages/\(Self.encodedID)/inline-image?source=cid:logo")
    }
}
