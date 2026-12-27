import Foundation
import Testing
@testable import Mxr

struct MxrSettingsWireTests {
    private func fixtureData(_ name: String) throws -> Data {
        let bundle = Bundle(for: SettingsBundleFinder.self)
        if let url = bundle.url(forResource: name, withExtension: "json", subdirectory: "Fixtures")
            ?? bundle.url(forResource: name, withExtension: "json") {
            return try Data(contentsOf: url)
        }
        let fallback = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("Fixtures")
            .appendingPathComponent("\(name).json")
        return try Data(contentsOf: fallback)
    }

    private func json(_ value: some Encodable) throws -> [String: Any] {
        let data = try JSONEncoder().encode(value)
        return try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    @Test func decodesAccountDetailsFromTheAccountsFixture() throws {
        let envelope = try MxrJSON.makeDecoder().decode(MxrAccountDetailsEnvelope.self, from: fixtureData("accounts"))
        let first = try #require(envelope.accounts.first)
        #expect(first.key == "personal")
        #expect(first.is_default)
        #expect(!first.config().is_default)
        #expect(first.isFullyEditable)
        #expect(first.sync == nil || first.sync?.isNull == true)
        #expect(first.identity?.tag == "DP")
    }

    @Test func jsonValueKeepsIntegersAndNulls() throws {
        let raw = #"{"port":993,"ratio":0.5,"name":"a","on":true,"none":null,"list":[1,"b"]}"#
        let value = try JSONDecoder().decode(MxrJSONValue.self, from: Data(raw.utf8))
        #expect(value["port"]?.intValue == 993)
        #expect(value["ratio"] == .double(0.5))
        #expect(value["none"]?.isNull == true)
        let again = try JSONSerialization.jsonObject(with: JSONEncoder().encode(value)) as? [String: Any]
        #expect(again?["port"] as? Int == 993)
        #expect(again?["none"] is NSNull)
    }

    @Test func outlookConfigMatchesTheWebAppKeysAndTokenRefs() throws {
        let personal = MxrAccountConfigInput.outlook(email: "me+x@outlook.com", work: false, isDefault: true)
        #expect(personal.key == "outlook-me+x@outlook.com")
        #expect(personal.sync?["type"]?.stringValue == "outlook_personal")
        #expect(personal.sync?["token_ref"]?.stringValue == "outlook-me%2Bx%40outlook%2Ecom")
        #expect(personal.authFlow == "device")

        let work = MxrAccountConfigInput.outlook(email: "a@corp.com", work: true, isDefault: false)
        #expect(work.key == "outlook-work-a@corp.com")
        #expect(work.send?["token_ref"]?.stringValue == "outlook-work-a%40corp%2Ecom")
    }

    @Test func tokenRefSegmentMatchesEncodeURIComponentPlusStarAndDot() {
        #expect(MxrAccountConfigInput.tokenRefSegment("a.b*c d") == "a%2Eb%2Ac%20d")
        #expect(MxrAccountConfigInput.tokenRefSegment("") == "account")
    }

    @Test func imapConfigSharesOnePasswordUnlessSendingHasItsOwn() throws {
        var form = MxrAccountConfigInput.ImapForm()
        form.email = "me@icloud.com"
        form.username = "me@icloud.com"
        form.imapUsername = "me"
        form.imapHost = "imap.mail.me.com"
        form.smtpHost = "smtp.mail.me.com"
        form.password = "secret"
        #expect(form.problem == nil)

        let shared = MxrAccountConfigInput.imap(form, isDefault: false)
        #expect(shared.key == "imap-me@icloud.com")
        #expect(shared.sync?["username"]?.stringValue == "me")
        #expect(shared.send?["username"]?.stringValue == "me@icloud.com")
        #expect(shared.sync?["port"]?.intValue == 993)
        #expect(shared.send?["password_ref"]?.stringValue == "imap:me@icloud.com")
        #expect(shared.authFlow == "auto")

        form.smtpPassword = "other"
        let split = MxrAccountConfigInput.imap(form, isDefault: false)
        #expect(split.send?["password_ref"]?.stringValue == "smtp:me@icloud.com")
        #expect(split.send?["password"]?.stringValue == "other")

        let encoded = try json(split)
        let sync = try #require(encoded["sync"] as? [String: Any])
        #expect(sync["port"] as? Int == 993)
    }

    @Test func imapFormNamesTheFirstMissingField() {
        var form = MxrAccountConfigInput.ImapForm()
        #expect(form.problem == "Enter the email address.")
        form.email = "me@example.com"
        form.imapHost = "imap.example.com"
        form.imapPort = "0"
        #expect(form.problem == "Enter an IMAP port from 1 to 65535.")
    }

    @Test func configInputEncodesMissingProvidersAsNull() throws {
        let input = MxrAccountConfigInput(key: "k", name: "n", email: "e@x", enabled: true, is_default: false, sync: nil, send: nil)
        let encoded = try json(input)
        #expect(encoded["sync"] is NSNull)
        #expect(encoded["send"] is NSNull)
    }

    @Test func authSessionStatesDriveTheSignInPanel() {
        let waiting = MxrAuthSession(session_id: "s", state: "waiting_for_user", user_code: "ABCD", verification_uri: "https://microsoft.com/devicelogin")
        #expect(!waiting.isTerminal)
        #expect(waiting.signInURL?.host() == "microsoft.com")
        #expect(waiting.statusLine(provider: "Microsoft").contains("Enter the code"))

        let failed = MxrAuthSession(session_id: "s", state: "failed", error: "denied")
        #expect(failed.isTerminal)
        #expect(failed.statusLine(provider: "Microsoft") == "Sign-in failed: denied Start over to try again.")
    }

    @Test func llmConfigRoundTripsUnknownFieldsAndPrunesEmptyOverrides() throws {
        let raw = #"{"enabled":true,"base_url":"http://x","model":"m","api_key_env":"","context_window":8192,"request_timeout_secs":30,"allow_cloud_relationship_data":false,"future_field":{"a":1},"overrides":{"summarize":null}}"#
        var config = try JSONDecoder().decode(MxrLlmConfig.self, from: Data(raw.utf8))
        #expect(config.problem == nil)
        #expect(config.contextWindow == 8192)

        config.setOverride("summarize", field: "model", value: .string(" big "))
        #expect(config.overrideString("summarize", "model") == "big")
        #expect(config.overrideEnabled("summarize") == nil)

        config.setOverride("summarize", field: "model", value: .string(""))
        #expect(config.raw["overrides"]?["summarize"]?.isNull == true)

        config.composeModel = "  "
        #expect(config.raw["compose_model"]?.isNull == true)

        let encoded = try json(config)
        #expect((encoded["future_field"] as? [String: Any])?["a"] as? Int == 1)
        #expect(encoded["context_window"] as? Int == 8192)
    }

    @Test func llmConfigNamesTheFirstInvalidField() {
        var config = MxrLlmConfig(raw: [:])
        #expect(config.problem == "Enter a base URL.")
        config.baseURL = "http://x"
        config.model = "m"
        config.contextWindow = 0
        #expect(config.problem == "The context window must be more than 0.")
    }

    @Test func chimePatchSendsOnlyChangedFields() throws {
        let encoded = try json(MxrChimePatch.sound("pop", for: .archived))
        #expect(encoded.keys.sorted() == ["archived"])
        #expect(encoded["archived"] as? String == "pop")
    }

    @Test func voiceProfileDecodesNanosecondTimestamps() throws {
        let raw = #"{"kind":"UserVoice","profile":{"account_id":"a","formality_score":0.7,"avg_sentence_len":11.25,"msg_count_used":40,"register_modes":[],"computed_at":"2026-01-02T03:04:05.123456789Z","source_hash":"h"}}"#
        let envelope = try MxrJSON.makeDecoder().decode(MxrVoiceEnvelope.self, from: Data(raw.utf8))
        let profile = try #require(envelope.profile)
        #expect(profile.computed_at != nil)
        #expect(MxrVoiceProfile.formality(profile.formality_score) == "Formal (0.70)")
        #expect(MxrVoiceProfile.formality(0.5) == "Neutral (0.50)")
        #expect(MxrVoiceProfile.formality(0.2) == "Casual (0.20)")

        let empty = try MxrJSON.makeDecoder().decode(MxrVoiceEnvelope.self, from: Data(#"{"kind":"UserVoice","profile":null}"#.utf8))
        #expect(empty.profile == nil)
    }

    @Test func llmFeatureChainPrefersTheEndpointThenFallbacks() throws {
        let raw = #"{"feature":"summarize","enabled":true,"model":"m","routed":false,"cloud":true,"endpoint":{"base_url":"http://a","model":"m","state":"cooling","retry_at":"2026-01-01T00:00:00Z","reason":"429","next":false},"fallback_endpoints":[{"base_url":"http://b","model":"n","state":"ok","next":true}]}"#
        let feature = try JSONDecoder().decode(MxrLlmFeatureStatus.self, from: Data(raw.utf8))
        #expect(feature.chain.count == 2)
        #expect(feature.chain.first?.retry_at != nil)
        #expect(feature.chain.last?.next == true)
        #expect(feature.title == "Summarize")
    }

    @Test func marginaliaSyncSummaryCountsItems() throws {
        let raw = #"{"kind":"MarginaliaSync","sync":{"items":1,"added":2,"removed":0,"forgotten":0,"failed":[]}}"#
        let envelope = try JSONDecoder().decode(MxrMarginaliaSyncEnvelope.self, from: Data(raw.utf8))
        #expect(envelope.sync.summary == "Read highlights on 1 item: 2 new, 0 removed.")
    }

    @Test func settingsProblemExplainsForbiddenAndMissingRoutes() {
        let forbidden = SettingsProblem(MxrAPIError.serverError(status: 403, code: nil, message: "no"), doing: "list devices")
        #expect(forbidden.title == "This phone cannot list devices.")
        let passthrough = SettingsProblem(SettingsProblem(title: "A", detail: "B"), doing: "x")
        #expect(passthrough.message == "A B")
    }
}

private final class SettingsBundleFinder {}
