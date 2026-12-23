import Foundation

extension AppStore {
    nonisolated static let boxCountsCacheKey = "boxcounts"

    func loadBoxCounts() async {
        let scope = selectedAccountID
        if isSampleMode {
            boxCounts = MxrBoxCounts(
                accountID: scope,
                owed: Int(SampleMailboxProvider.desk().owed.total),
                promises: SampleMailboxProvider.commitments(status: "open").count,
                deliveries: SampleMailboxProvider.deliveries(filter: "active").count
            )
            return
        }
        guard let creds = credentials else { return }
        let api = api
        let promiseAccounts = scope.map { [$0] } ?? accounts.map(\.id)
        async let owed = Self.owedCount(api: api, scope: scope)
        async let promises = Self.openPromiseCount(api: api, accountIDs: promiseAccounts)
        async let deliveries = Self.activeDeliveryCount(api: api, scope: scope)
        let fresh = MxrBoxCounts(accountID: scope, owed: await owed, promises: await promises, deliveries: await deliveries)
        guard selectedAccountID == scope, credentials?.cacheNamespace == creds.cacheNamespace else { return }
        let counts = fresh.merged(over: boxCounts)
        boxCounts = counts
        await cache.saveSnapshot(counts, key: Self.boxCountsCacheKey, namespace: creds.cacheNamespace)
    }

    func restoreBoxCounts(namespace: String) async {
        if let snap = await cache.loadSnapshot(MxrBoxCounts.self, key: Self.boxCountsCacheKey, namespace: namespace) {
            boxCounts = snap.value
        }
    }

    func boxCount(_ box: String) -> Int {
        boxCounts?.count(box, accountID: selectedAccountID) ?? 0
    }

    private nonisolated static func owedCount(api: MxrAPIClient, scope: String?) async -> Int? {
        guard let desk = try? await api.fetchDesk(accountID: scope, laneLimit: 1) else { return nil }
        return Int(desk.owed.total)
    }

    private nonisolated static func activeDeliveryCount(api: MxrAPIClient, scope: String?) async -> Int? {
        try? await api.fetchDeliveries(filter: "active", accountID: scope).count
    }

    private nonisolated static func openPromiseCount(api: MxrAPIClient, accountIDs: [String]) async -> Int? {
        guard !accountIDs.isEmpty else { return nil }
        var total = 0
        for accountID in accountIDs {
            guard let open = try? await api.fetchCommitments(accountID: accountID, status: "open") else { return nil }
            total += open.count
        }
        return total
    }
}
