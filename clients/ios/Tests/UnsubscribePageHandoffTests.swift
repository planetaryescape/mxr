import Foundation
import Testing
@testable import Mxr

struct UnsubscribePageHandoffTests {
    private func client(host: String) -> MxrAPIClient {
        MxrAPIClient(
            credentials: MxrCredentials(serverURL: "https://\(host)", accessToken: "phone-1:secret", deviceName: "Test phone", clientID: "phone-1"),
            protocolClasses: [StubURLProtocol.self]
        )
    }

    private func decode(_ json: String) throws -> MxrUnsubscribePurgeResult {
        try #require(try MxrJSON.makeDecoder().decode(MxrUnsubscribePurgeResponse.self, from: Data(json.utf8)).result)
    }

    @Test func everyRequestDeclaresTheAppProtocol() async throws {
        let host = "protocol-header.mxr.test"
        StubURLProtocol.stub(host: host, .init(status: 200, body: """
        {"protocol_version":39,"min_protocol_version":36,"host_id":"host","workspace":{"workspace_id":"w","recovery_generation":"g"},
         "client_id":"phone-1","capabilities":["mail_read","remote_admin"]}
        """))
        let ready = try await client(host: host).fetchRemoteReady()
        #expect(ready.capabilities.contains("remote_admin"))
        let sent = StubURLProtocol.seen(host: host)
        #expect(sent.first?.value(forHTTPHeaderField: MxrAPIClient.protocolHeader) == String(MxrAPIClient.expectedProtocol))
    }

    @Test func aHostThatHandsThePageBackIsCommittedAndThePhoneOpensTheReturnedPage() async throws {
        let preview = try decode("""
        {"ok":true,"result":{"address":"news@shop.example","query":"from:news@shop.example","dry_run":true,
         "method":{"HttpLink":{"url":"https://shop.example/leave"}},"status":"preview","message_count":2,"archived_count":0,
         "message_ids":["m1","m2"],"preview_token":"tok-1","open_url":"https://shop.example/leave"}}
        """)
        #expect(preview.handsPageToDevice)
        #expect(preview.pageToOpen == nil)

        let host = "open-page.mxr.test"
        StubURLProtocol.stub(host: host, .init(status: 200, body: """
        {"ok":true,"result":{"address":"news@shop.example","query":"from:news@shop.example","dry_run":false,
         "method":{"HttpLink":{"url":"https://shop.example/leave"}},"status":"open_page","message_count":2,"archived_count":2,
         "message_ids":["m1","m2"],"mutation_id":"mut-1","open_url":"https://shop.example/leave"}}
        """))
        let result = try await client(host: host).commitUnsubscribe(
            address: "news@shop.example",
            accountID: nil,
            previewToken: "tok-1",
            archive: true,
            archiveOnNoMethod: false
        )
        #expect(result.status == MxrUnsubscribePurgeResult.openedPageStatus)
        #expect(result.pageToOpen == URL(string: "https://shop.example/leave"))
        #expect(result.archived_count == 2)
        #expect(StubURLProtocol.seen(host: host).first?.url?.path == "/api/v1/mail/actions/unsubscribe-preview/commit")
    }

    @Test func anOlderHostWithoutThePageHandoffLeavesThePhoneToOpenThePage() throws {
        let preview = try decode("""
        {"ok":true,"result":{"address":"news@shop.example","query":"from:news@shop.example","dry_run":true,
         "method":{"BodyLink":{"url":"https://shop.example/leave"}},"status":"preview","message_count":2,"archived_count":0,
         "message_ids":["m1","m2"],"preview_token":"tok-1"}}
        """)
        #expect(!preview.handsPageToDevice)
        #expect(preview.method.opensPage == "https://shop.example/leave")
    }

    @Test func aPageThatIsNotAWebAddressIsNotOpened() throws {
        let result = try decode("""
        {"ok":true,"result":{"address":"news@shop.example","query":"q","dry_run":false,
         "method":{"HttpLink":{"url":"javascript:alert(1)"}},"status":"open_page","message_count":0,"archived_count":0,
         "message_ids":[],"open_url":"javascript:alert(1)"}}
        """)
        #expect(result.pageToOpen == nil)
    }

    @Test func theCountNamesAllMailFromTheSenderThatTheArchiveStepActsOn() throws {
        func preview(_ count: Int) throws -> MxrUnsubscribePurgeResult {
            try decode("""
            {"ok":true,"result":{"address":"a@b.example","query":"from:a@b.example","dry_run":true,"method":"None",
             "status":"preview","message_count":\(count),"archived_count":0,"message_ids":[]}}
            """)
        }
        #expect(try preview(0).footprintLine == "No mail from this sender.")
        #expect(try preview(1).footprintLine == "1 email from this sender.")
        #expect(try preview(12).footprintLine == "12 emails from this sender.")
        #expect(!(try preview(12).footprintLine.contains("Inbox")))
    }
}
