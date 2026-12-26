import Foundation
import MxrCore
import os
import Testing

struct MxrCoreTests {
    @Test func protocolCompatibilityChecksRange() {
        #expect(MxrProtocol.isCompatible(remoteCurrent: 41, remoteMin: 36))
        #expect(MxrProtocol.isCompatible(remoteCurrent: 36, remoteMin: 36))
        #expect(!MxrProtocol.isCompatible(remoteCurrent: 35, remoteMin: 35))
        #expect(!MxrProtocol.isCompatible(remoteCurrent: 45, remoteMin: 42))
        #expect(MxrProtocol.isServerVersionSupported(36))
        #expect(!MxrProtocol.isServerVersionSupported(35))
    }

    @Test func workspaceHeaderRoundTripsAndRejectsInvalidPayloads() throws {
        let workspace = MxrWorkspaceIdentity(workspace_id: "ws-1", recovery_generation: "gen-2")
        let header = try #require(workspace.headerJSON)
        let parsed = try MxrWorkspaceIdentity.parseHeader(header)
        #expect(parsed == workspace)
        #expect(try MxrWorkspaceIdentity.parseHeader(nil) == nil)

        #expect(throws: MxrError.self) {
            _ = try MxrWorkspaceIdentity.parseHeader("")
        }
        #expect(throws: MxrError.self) {
            _ = try MxrWorkspaceIdentity.parseHeader("not-json")
        }
        #expect(throws: MxrError.self) {
            _ = try MxrWorkspaceIdentity.parseHeader("{\"workspace_id\":\"\",\"recovery_generation\":\"1\"}")
        }
    }

    @Test func workspaceTrackerNotifiesOnlyOnChangeAndSupportsUnsubscribe() {
        let tracker = MxrWorkspaceTracker()
        let seen = OSAllocatedUnfairLock(initialState: [MxrWorkspaceIdentity]())
        let unsubscribe = tracker.subscribe { workspace in
            seen.withLock { $0.append(workspace) }
        }

        let first = MxrWorkspaceIdentity(workspace_id: "ws-a", recovery_generation: "1")
        let second = MxrWorkspaceIdentity(workspace_id: "ws-b", recovery_generation: "2")
        let third = MxrWorkspaceIdentity(workspace_id: "ws-c", recovery_generation: "3")

        #expect(!tracker.observe(first))
        #expect(tracker.generation == 0)
        #expect(!tracker.observe(first))
        #expect(tracker.generation == 0)

        #expect(tracker.observe(second))
        #expect(tracker.generation == 1)
        #expect(tracker.current == second)

        unsubscribe()
        #expect(tracker.observe(third))
        #expect(tracker.generation == 2)
        #expect(seen.withLock { $0 } == [second])

        tracker.reset(to: first)
        #expect(tracker.generation == 3)
        tracker.reset(to: first)
        #expect(tracker.generation == 3)
        tracker.reset(to: nil)
        #expect(tracker.generation == 4)
    }

    @Test func urlBuilderNormalizesAndEncodesSegmentsOnce() throws {
        #expect(try MxrURLBuilder.normalizeBaseURL("127.0.0.1:4123/").absoluteString == "http://127.0.0.1:4123")
        #expect(try MxrURLBuilder.normalizeBaseURL("localhost:4123").absoluteString == "http://localhost:4123")
        #expect(try MxrURLBuilder.normalizeBaseURL("localhost.attacker.example").absoluteString == "https://localhost.attacker.example")
        #expect(try MxrURLBuilder.normalizeBaseURL("mxr.example.com///").absoluteString == "https://mxr.example.com")
        #expect(throws: MxrError.invalidURL) {
            _ = try MxrURLBuilder.normalizeBaseURL("   ")
        }

        let base = try MxrURLBuilder.normalizeBaseURL("https://mxr.test")
        let url = try MxrURLBuilder.buildURL(
            base: base,
            pathSegments: ["api", "v1", "mail", "deliveries", "a b%/c:é", "resolve"],
            query: [URLQueryItem(name: "dry_run", value: "true")]
        )
        #expect(url.absoluteString == "https://mxr.test/api/v1/mail/deliveries/a%20b%25%2Fc%3A%C3%A9/resolve?dry_run=true")
    }

    @Test func accessKeyValidationRejectsMalformedKeys() {
        #expect(MxrURLBuilder.validateAccessKeyShape("") != nil)
        #expect(MxrURLBuilder.validateAccessKeyShape("browser:abc:" + String(repeating: "a", count: 64)) != nil)
        #expect(MxrURLBuilder.validateAccessKeyShape("device-1:UPPER" + String(repeating: "a", count: 59)) != nil)
        #expect(MxrURLBuilder.validateAccessKeyShape("device-1:" + String(repeating: "f", count: 64)) == nil)
    }

    @Test func pairingSecretsGenerateHexAndSHA256Verifiers() {
        let secrets = PairingDraftSecrets.generate()
        #expect(secrets.mailSecret.count == 64)
        #expect(secrets.cleanupSecret.count == 64)
        #expect(secrets.mailVerifier == MxrAttachmentCodec.sha256Hex(of: Data(secrets.mailSecret.utf8)))
        #expect(secrets.cleanupVerifier == MxrAttachmentCodec.sha256Hex(of: Data(secrets.cleanupSecret.utf8)))
    }

    @Test func attachmentChunkPlanReconstructsExactBytes() {
        let payload = Data("hello swift sdk attachment".utf8)
        let plan = MxrAttachmentCodec.buildChunkPlan(data: payload, resourceID: "res-1", chunkSize: 7)
        #expect(plan.resourceID == "res-1")
        #expect(plan.totalBytes == UInt64(payload.count))
        #expect(plan.chunks.count == 4)
        let rebuilt = plan.chunks.reduce(into: Data()) { acc, item in
            if let decoded = Data(base64Encoded: item.base64) {
                acc.append(decoded)
            }
        }
        #expect(rebuilt == payload)
        #expect(MxrAttachmentCodec.sha256Hex(of: rebuilt) == plan.sha256Hex)
    }

    @Test func liveEventToleratesUnknownFutureEvents() throws {
        let json = Data("""
        {"event":"FutureMailboxEvent","custom_flag":true,"count":42}
        """.utf8)
        let decoded = try MxrJSON.makeDecoder().decode(MxrLiveEvent.self, from: json)
        #expect(decoded.event == "FutureMailboxEvent")
        #expect(!decoded.isKnownEvent)
        #expect(decoded.rawFields["custom_flag"] == .bool(true))
        #expect(decoded.rawFields["count"] == .integer(42))

        let constructed = MxrLiveEvent(
            event: "FutureMailboxEvent",
            account_id: "acct-9",
            rawFields: ["custom_flag": .bool(true)]
        )
        let encoded = try MxrJSON.makeEncoder().encode(constructed)
        let roundTripped = try MxrJSON.makeDecoder().decode(MxrLiveEvent.self, from: encoded)
        #expect(roundTripped.event == "FutureMailboxEvent")
        #expect(roundTripped.account_id == "acct-9")
        #expect(roundTripped.rawFields["custom_flag"] == .bool(true))
    }

    @Test func jsonDecoderParsesFractionalStandardDayAndUnixDates() throws {
        struct Sample: Decodable {
            let a: Date
            let b: Date
            let c: Date
            let d: Date
        }
        let raw = Data("""
        {
          "a": "2026-12-23T13:37:25.123Z",
          "b": "2026-12-23T13:37:25Z",
          "c": "2026-12-23",
          "d": 1700000000
        }
        """.utf8)
        let decoded = try MxrJSON.makeDecoder().decode(Sample.self, from: raw)
        #expect(decoded.a.timeIntervalSince1970 > 1700000000)
        #expect(decoded.b.timeIntervalSince1970 > 1700000000)
        #expect(decoded.c.timeIntervalSince1970 > 1700000000)
        #expect(decoded.d == Date(timeIntervalSince1970: 1700000000))
    }
}
