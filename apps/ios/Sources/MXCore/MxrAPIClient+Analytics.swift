import Foundation

extension MxrAPIClient {
    private struct RowsEnvelope<Row: Decodable & Sendable>: Decodable, Sendable {
        let rows: [Row]
    }

    public func fetchStorageBreakdown(groupBy: String, limit: Int = 50) async throws -> [MxrStorageBucket] {
        let env: RowsEnvelope<MxrStorageBucket> = try await get(
            "/api/v1/platform/analytics/storage-breakdown",
            query: [URLQueryItem(name: "group_by", value: groupBy), URLQueryItem(name: "limit", value: String(limit))]
        )
        return env.rows
    }

    public func fetchLargestMessages(sinceDays: Int, limit: Int = 25) async throws -> [MxrLargestMessage] {
        let env: RowsEnvelope<MxrLargestMessage> = try await get(
            "/api/v1/platform/analytics/largest-messages",
            query: [URLQueryItem(name: "limit", value: String(limit)), URLQueryItem(name: "since_days", value: String(sinceDays))]
        )
        return env.rows
    }

    public func fetchStaleThreads(perspective: String, withinDays: Int, olderThanDays: Int = 14) async throws -> [MxrStaleThread] {
        let env: RowsEnvelope<MxrStaleThread> = try await get(
            "/api/v1/platform/analytics/stale-threads",
            query: [
                URLQueryItem(name: "perspective", value: perspective),
                URLQueryItem(name: "older_than_days", value: String(olderThanDays)),
                URLQueryItem(name: "within_days", value: String(withinDays)),
                URLQueryItem(name: "limit", value: "50")
            ]
        )
        return env.rows
    }

    public func fetchContactAsymmetry(limit: Int = 40) async throws -> [MxrContactAsymmetry] {
        let env: RowsEnvelope<MxrContactAsymmetry> = try await get(
            "/api/v1/platform/analytics/contact-asymmetry",
            query: [URLQueryItem(name: "limit", value: String(limit))]
        )
        return env.rows
    }

    public func fetchContactDecay(thresholdDays: Int, limit: Int = 40) async throws -> [MxrContactDecay] {
        let env: RowsEnvelope<MxrContactDecay> = try await get(
            "/api/v1/platform/analytics/contact-decay",
            query: [
                URLQueryItem(name: "threshold_days", value: String(thresholdDays)),
                URLQueryItem(name: "max_lookback_days", value: "365"),
                URLQueryItem(name: "limit", value: String(limit))
            ]
        )
        return env.rows
    }

    public func fetchResponseTime(sinceDays: Int, direction: String) async throws -> MxrResponseTimeSummary {
        struct Env: Decodable { let summary: MxrResponseTimeSummary }
        let env: Env = try await get(
            "/api/v1/platform/analytics/response-time",
            query: [URLQueryItem(name: "since_days", value: String(sinceDays)), URLQueryItem(name: "direction", value: direction)]
        )
        return env.summary
    }

    public func fetchWrapped(since: Date, until: Date) async throws -> MxrWrappedSummary {
        struct Env: Decodable { let summary: MxrWrappedSummary }
        let env: Env = try await get(
            "/api/v1/platform/analytics/wrapped",
            query: [
                URLQueryItem(name: "since_unix", value: String(Int64(since.timeIntervalSince1970))),
                URLQueryItem(name: "until_unix", value: String(Int64(until.timeIntervalSince1970))),
                URLQueryItem(name: "label", value: "wrapped")
            ]
        )
        return env.summary
    }

    public func fetchCadenceDrift(accountID: String?) async throws -> [MxrCadenceDriftRow] {
        let query = accountID.map { [URLQueryItem(name: "account", value: $0)] } ?? []
        let env: RowsEnvelope<MxrCadenceDriftRow> = try await get("/api/v1/platform/analytics/cadence-drift", query: query)
        return env.rows
    }

    public func fetchCadenceWatchlist(accountID: String?) async throws -> [MxrCadenceWatchEntry] {
        struct Env: Decodable { let entries: [MxrCadenceWatchEntry] }
        let query = accountID.map { [URLQueryItem(name: "account", value: $0)] } ?? []
        let env: Env = try await get("/api/v1/platform/cadence/watch", query: query)
        return env.entries
    }

    public func watchCadence(accountID: String?, email: String, expectedDays: Double?) async throws {
        struct Body: Encodable {
            let account_id: String?
            let email: String
            let expected_days: Double?
        }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post(
            "/api/v1/platform/cadence/watch",
            body: Body(account_id: accountID, email: email, expected_days: expectedDays)
        )
    }

    public func unwatchCadence(accountID: String?, email: String) async throws {
        struct Body: Encodable {
            let account_id: String?
            let email: String
        }
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post("/api/v1/platform/cadence/unwatch", body: Body(account_id: accountID, email: email))
    }

    public func fetchSenderSubscriptions(accountID: String?, limit: Int = 100) async throws -> [MxrSenderSubscription] {
        struct Env: Decodable { let subscriptions: [MxrSenderSubscription] }
        var query = [URLQueryItem(name: "limit", value: String(limit))]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: Env = try await get("/api/v1/platform/subscriptions", query: query)
        return env.subscriptions
    }

    public func fetchSearchGroups(query text: String, groupBy: String, accountID: String?, limit: Int = 50) async throws -> MxrSearchGroups {
        var query = [
            URLQueryItem(name: "q", value: text),
            URLQueryItem(name: "mode", value: "lexical"),
            URLQueryItem(name: "group_by", value: groupBy),
            URLQueryItem(name: "limit", value: String(limit))
        ]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        return try await get("/api/v1/mail/search/groups", query: query)
    }
}

extension MxrAPIClient {
    public func rebuildAnalytics() async throws {
        let _: MxrLooseJSON = try await post("/api/v1/platform/analytics/rebuild", body: MxrEmptyBody())
    }
}
