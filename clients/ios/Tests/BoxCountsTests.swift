import Foundation
import Testing
@testable import Mxr

struct BoxCountsTests {
    @Test func countsShowOnlyForTheScopeTheyWereLoadedFor() {
        let counts = MxrBoxCounts(accountID: "work", owed: 3, promises: 2, deliveries: 1)
        #expect(counts.count("owed", accountID: "work") == 3)
        #expect(counts.count("promises", accountID: "work") == 2)
        #expect(counts.count("deliveries", accountID: "work") == 1)
        #expect(counts.count("owed", accountID: nil) == nil)
        #expect(counts.count("owed", accountID: "personal") == nil)
        #expect(counts.count("focus", accountID: "work") == nil)
    }

    @Test func aFailedFetchKeepsTheLastRealCountAndNeverGuesses() {
        let cached = MxrBoxCounts(accountID: nil, owed: 4, promises: 1, deliveries: 2)
        let fresh = MxrBoxCounts(accountID: nil, owed: 5, promises: nil, deliveries: nil)
        let merged = fresh.merged(over: cached)
        #expect(merged == MxrBoxCounts(accountID: nil, owed: 5, promises: 1, deliveries: 2))

        let unknown = MxrBoxCounts(accountID: nil, owed: nil, promises: nil, deliveries: nil)
        #expect(unknown.merged(over: nil).count("owed", accountID: nil) == nil)
    }

    @Test func countsFromAnotherScopeAreNotCarriedOver() {
        let cached = MxrBoxCounts(accountID: "work", owed: 4, promises: 1, deliveries: 2)
        let fresh = MxrBoxCounts(accountID: "personal", owed: nil, promises: 0, deliveries: nil)
        #expect(fresh.merged(over: cached) == fresh)
    }

    @Test func countsRoundTripThroughTheSnapshotCache() async {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let cache = MxrCacheStore(directory: dir)
        let counts = MxrBoxCounts(accountID: nil, owed: 7, promises: nil, deliveries: 0)
        await cache.saveSnapshot(counts, key: AppStore.boxCountsCacheKey, namespace: "ns")
        let loaded = await cache.loadSnapshot(MxrBoxCounts.self, key: AppStore.boxCountsCacheKey, namespace: "ns")
        #expect(loaded?.value == counts)
        try? FileManager.default.removeItem(at: dir)
    }

    @Test func sampleCountsMatchTheSampleScreens() {
        #expect(Int(SampleMailboxProvider.desk().owed.total) > 0)
        #expect(!SampleMailboxProvider.commitments(status: "open").isEmpty)
        #expect(!SampleMailboxProvider.deliveries(filter: "active").isEmpty)
    }
}

struct WrappedStoryStepTests {
    @Test func stepsStayInsideTheTiles() {
        #expect(WrappedText.step(0, by: -1, count: 5) == 0)
        #expect(WrappedText.step(0, by: 1, count: 5) == 1)
        #expect(WrappedText.step(4, by: 1, count: 5) == 4)
        #expect(WrappedText.step(3, by: -1, count: 5) == 2)
        #expect(WrappedText.step(2, by: 1, count: 0) == 0)
    }
}
