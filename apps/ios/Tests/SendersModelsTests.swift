import Foundation
import Testing
@testable import Mxr

struct SendersModelsTests {
    private let decoder = MxrJSON.makeDecoder()

    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try decoder.decode(type, from: Data(json.utf8))
    }

    @Test func decodesSenderProfileWithRelationshipAndRecentMail() throws {
        let json = """
        {"kind":"SenderProfile","profile":{
          "account_id":"0b6f0c1e-1111-4a4a-9c9c-000000000001",
          "email":"news@shop.example",
          "display_name":"Shop Weekly",
          "first_seen_at":"2025-03-01T10:00:00Z",
          "last_seen_at":"2026-12-16T09:30:00Z",
          "last_inbound_at":"2026-12-16T09:30:00Z",
          "total_inbound":40,"total_outbound":2,"replied_count":1,
          "cadence_days_p50":7.2,
          "is_list_sender":true,"list_id":"weekly.shop.example",
          "open_thread_count":1,
          "inbound_storage_bytes":5242880,"outbound_storage_bytes":0,
          "attachment_count":3,"attachment_bytes":1048576,
          "response_histogram":[{"upper_bound_seconds":3600,"count":1}],
          "weekly_activity":[{"week_start":"2026-12-14T00:00:00Z","inbound_count":1,"outbound_count":0}],
          "recent_messages":[{"message_id":"m1","thread_id":"t1","subject":"Sale","snippet":"40% off","from_email":"news@shop.example","date":"2026-12-16T09:30:00Z","direction":"inbound","has_attachments":false}],
          "relationship":{"account_id":"0b6f0c1e-1111-4a4a-9c9c-000000000001","email":"news@shop.example",
            "summary":{"text":"A weekly shop newsletter.","model":"local","known_topics":["sales"],"computed_at":"2026-12-01T00:00:00Z","source_hash":"abc"},
            "open_commitments":[{"id":"c1","account_id":"0b6f0c1e-1111-4a4a-9c9c-000000000001","email":"news@shop.example","thread_id":"t1","direction":"theirs","status":"open","who_owes":"Shop","what":"Ship the order","by_when":"2026-12-20T00:00:00Z","evidence_msg_id":"m1","extracted_at":"2026-12-16T10:00:00Z"}]}
        }}
        """
        let profile = try #require(try decode(MxrSenderProfileEnvelope.self, json).profile)
        #expect(profile.title == "Shop Weekly")
        #expect(profile.totalMessages == 42)
        #expect(profile.replyRate == 1.0 / 40.0)
        #expect(profile.cadenceText == "Every 7 days")
        #expect(profile.recent_messages.first?.thread_id == "t1")
        #expect(profile.relationship?.summary?.known_topics == ["sales"])
        #expect(profile.relationship?.open_commitments.first?.date_unverified == false)
        #expect(profile.relationship?.open_commitments.first?.by_when != nil)
    }

    @Test func decodesMissingSenderProfileAsNil() throws {
        let env = try decode(MxrSenderProfileEnvelope.self, #"{"kind":"SenderProfile","profile":null}"#)
        #expect(env.profile == nil)
    }

    @Test func senderTitleFallsBackToEmailAndCadenceHandlesEdges() throws {
        let json = """
        {"account_id":"a","email":"alerts@status.example","display_name":"  ",
         "first_seen_at":"2026-01-01T00:00:00Z","last_seen_at":"2026-01-02T00:00:00Z",
         "total_inbound":0,"total_outbound":0,"replied_count":0,"is_list_sender":false,"open_thread_count":0,
         "cadence_days_p50":0.4}
        """
        let profile = try decode(MxrSenderProfile.self, json)
        #expect(profile.title == "alerts@status.example")
        #expect(profile.replyRate == nil)
        #expect(profile.cadenceText == "More than once a day")
        #expect(profile.recent_messages.isEmpty)
    }

    @Test func decodesSubscriptionsAndSorts() throws {
        let json = """
        {"subscriptions":[
          {"account_id":"a","sender_name":null,"sender_email":"b@x.example","message_count":3,"latest_message_id":"m1","latest_thread_id":"t1","latest_subject":"Hi","latest_snippet":"","latest_date":"2026-12-10T00:00:00Z","latest_has_attachments":false,"unread":false},
          {"account_id":"a","sender_name":"Alpha","sender_email":"a@x.example","message_count":10,"latest_message_id":"m2","latest_thread_id":"t2","latest_subject":"Yo","latest_snippet":"","latest_date":"2026-12-01T00:00:00Z","latest_has_attachments":true,"unread":true}
        ]}
        """
        let items = try decode(MxrSubscriptionsEnvelope.self, json).subscriptions
        #expect(items.count == 2)
        #expect(items[0].displayName == "b@x.example")
        #expect(MxrSubscriptionSort.volume.sorted(items).map(\.sender_email) == ["a@x.example", "b@x.example"])
        #expect(MxrSubscriptionSort.recent.sorted(items).map(\.sender_email) == ["b@x.example", "a@x.example"])
        #expect(MxrSubscriptionSort.name.sorted(items).map(\.displayName) == ["Alpha", "b@x.example"])
    }

    @Test func subscriptionsShowOpenRateAndSortLeastOpenedFirst() throws {
        let json = """
        {"subscriptions":[
          {"account_id":"a","sender_name":"Read","sender_email":"read@x.example","message_count":10,"opened_count":9,"archived_unread_count":0,"latest_message_id":"m1","latest_thread_id":"t1","latest_subject":"","latest_snippet":"","latest_date":"2026-12-10T00:00:00Z"},
          {"account_id":"a","sender_name":"Ignored","sender_email":"ignored@x.example","message_count":4,"opened_count":0,"archived_unread_count":1,"latest_message_id":"m2","latest_thread_id":"t2","latest_subject":"","latest_snippet":"","latest_date":"2026-12-01T00:00:00Z"},
          {"account_id":"a","sender_name":"Buried","sender_email":"buried@x.example","message_count":8,"opened_count":0,"archived_unread_count":8,"latest_message_id":"m3","latest_thread_id":"t3","latest_subject":"","latest_snippet":"","latest_date":"2026-12-02T00:00:00Z"},
          {"account_id":"a","sender_name":"Old","sender_email":"old@x.example","message_count":50,"latest_message_id":"m4","latest_thread_id":"t4","latest_subject":"","latest_snippet":"","latest_date":"2026-12-03T00:00:00Z"}
        ]}
        """
        let items = try decode(MxrSubscriptionsEnvelope.self, json).subscriptions
        #expect(items[0].openRateText == "90% read")
        #expect(items[1].openRateText == "0% read")
        #expect(items[3].opened_count == nil)
        #expect(items[3].openRateText == nil)
        #expect(MxrSubscriptionSort.leastOpened.title == "Least read")
        #expect(MxrSubscriptionSort.leastOpened.sorted(items).map(\.sender_email) == [
            "buried@x.example", "ignored@x.example", "read@x.example", "old@x.example"
        ])
    }

    @Test func decodesEveryUnsubscribeMethodShape() throws {
        #expect(try decode(MxrUnsubscribeMethod.self, #""None""#) == .none)
        #expect(try decode(MxrUnsubscribeMethod.self, #"{"OneClick":{"url":"https://x.example/u"}}"#) == .oneClick(url: "https://x.example/u"))
        #expect(try decode(MxrUnsubscribeMethod.self, #"{"HttpLink":{"url":"https://x.example/p"}}"#).opensPage == "https://x.example/p")
        #expect(try decode(MxrUnsubscribeMethod.self, #"{"Mailto":{"address":"u@x.example","subject":"unsubscribe"}}"#) == .mailto(address: "u@x.example", subject: "unsubscribe"))
        #expect(try decode(MxrUnsubscribeMethod.self, #"{"BodyLink":{"url":"https://x.example/b"}}"#) == .bodyLink(url: "https://x.example/b"))
        #expect(MxrUnsubscribeMethod.oneClick(url: "u").opensPage == nil)
    }

    @Test func decodesUnsubscribePreviewWithToken() throws {
        let json = """
        {"ok":true,"result":{"address":"news@shop.example","query":"from:news@shop.example","dry_run":true,
         "method":{"OneClick":{"url":"https://shop.example/u"}},"status":"preview","message_count":12,"archived_count":0,
         "message_ids":["m1","m2"],"preview_token":"tok-1"}}
        """
        let result = try #require(try decode(MxrUnsubscribePurgeResponse.self, json).result)
        #expect(result.preview_token == "tok-1")
        #expect(result.hasMethod)
        #expect(result.message_count == 12)
        #expect(result.account_id == nil)

        let noMethod = """
        {"ok":false,"result":{"address":"x@y.example","query":"q","dry_run":true,"method":"None","status":"no_method",
         "message_count":2,"archived_count":0,"message_ids":[],"preview_token":"tok-2"}}
        """
        let empty = try #require(try decode(MxrUnsubscribePurgeResponse.self, noMethod).result)
        #expect(!empty.hasMethod)
    }

    @Test func aPageOpenedOnThePhoneKeepsThePreviewedSelection() throws {
        let json = """
        {"ok":true,"result":{"address":"news@shop.example","query":"from:news@shop.example","account_id":"acc-1","dry_run":true,
         "method":{"HttpLink":{"url":"https://shop.example/leave"}},"status":"preview","message_count":2,"archived_count":0,
         "message_ids":["m1","m2"],"preview_token":"tok-1"}}
        """
        let preview = try #require(try decode(MxrUnsubscribePurgeResponse.self, json).result)
        #expect(preview.method.opensPage == "https://shop.example/leave")

        let kept = preview.openedOnPhone(archived: nil)
        #expect(kept.status == MxrUnsubscribePurgeResult.openedPageStatus)
        #expect(kept.archived_count == 0)
        #expect(kept.mutation_id == nil)
        #expect(kept.message_ids == ["m1", "m2"])
        #expect(kept.account_id == "acc-1")

        let archive = try decode(MxrMutationResult.self, #"{"requested":2,"succeeded":2,"mutation_id":"mut-9","undo_unavailable":false}"#)
        let archived = preview.openedOnPhone(archived: archive)
        #expect(archived.archived_count == 2)
        #expect(archived.mutation_id == "mut-9")
        #expect(!archived.dry_run)
    }

    @MainActor
    @Test func readingUnsubscribeListsEveryIssueFromThatSenderAndAccount() {
        let store = AppStore()
        func issue(_ key: String, sender: String, account: String = "acc-1", later: Bool = false) -> MxrReadingItem {
            MxrReadingItem(item_key: key, account_id: account, message_id: "m-\(key)", thread_id: "t-\(key)", title: key, source: "Shop", sender_email: sender, on_later: later)
        }
        let current = issue("one", sender: "News@Shop.example")
        store.readingData = MxrReadingEditionData(
            bands: [MxrReadingBandGroup(band: "tonight", label: "Tonight", items: [current, issue("other", sender: "hi@elsewhere.example")])],
            later: [issue("two", sender: "news@shop.example", later: true), issue("three", sender: "news@shop.example", account: "acc-2", later: true)],
            later_count: 2
        )
        #expect(store.readingIssues(from: current).map(\.item_key) == ["one", "two"])

        let detached = issue("gone", sender: "news@shop.example")
        #expect(store.readingIssues(from: detached).map(\.item_key) == ["gone", "one", "two"])

        let target = store.readingUnsubscribeTarget(current)
        #expect(target.address == "News@Shop.example")
        #expect(target.accountID == "acc-1")
        #expect(target.name == "Shop")
    }

    @Test func mailboxLensParameterMatchesServerQueryNames() {
        #expect(MxrAPIClient.mailboxLensParameter("label") == "label_id")
        #expect(MxrAPIClient.mailboxLensParameter("category") == "category_id")
        #expect(MxrAPIClient.mailboxLensParameter("saved_search") == "saved_search")
        #expect(MxrAPIClient.mailboxLensParameter("inbox") == "label_id")
    }

    @Test func sampleSenderDataIsNotEmpty() throws {
        #expect(!SampleSenders.subscriptions().isEmpty)
        let profile = try #require(SampleSenders.profile(email: "news@platformer.news", name: "Platformer"))
        #expect(profile.title == "Platformer")
    }
}
