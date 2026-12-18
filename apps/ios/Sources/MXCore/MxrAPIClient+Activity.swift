import Foundation

public struct MxrActivityQuery: Sendable, Equatable {
    public var since: Date?
    public var query: String?
    public var actions: [String]
    public var limit: Int
    public var cursor: MxrActivityCursor?

    public init(since: Date? = nil, query: String? = nil, actions: [String] = [], limit: Int = 100, cursor: MxrActivityCursor? = nil) {
        self.since = since
        self.query = query
        self.actions = actions
        self.limit = limit
        self.cursor = cursor
    }

    var items: [URLQueryItem] {
        var items: [URLQueryItem] = []
        if let since {
            items.append(URLQueryItem(name: "since", value: String(Int64(since.timeIntervalSince1970 * 1000))))
        }
        if let query, !query.trimmingCharacters(in: .whitespaces).isEmpty {
            items.append(URLQueryItem(name: "query", value: query.trimmingCharacters(in: .whitespaces)))
        }
        for action in actions {
            items.append(URLQueryItem(name: "action", value: action))
        }
        items.append(URLQueryItem(name: "limit", value: String(limit)))
        if let cursor {
            items.append(URLQueryItem(name: "cursor", value: cursor.queryValue))
        }
        return items
    }
}

extension MxrAPIClient {
    public func fetchActivity(_ query: MxrActivityQuery) async throws -> MxrActivityPage {
        try await get("/api/v1/admin/activity", query: query.items)
    }

    public func redactActivity(ids: [Int64], dryRun: Bool) async throws -> MxrActivityAffected {
        struct Body: Encodable {
            let ids: [Int64]
            let dry_run: Bool
        }
        return try await post("/api/v1/admin/activity/redact", body: Body(ids: ids, dry_run: dryRun))
    }

    public func setActivityRecording(paused: Bool) async throws {
        struct PauseBody: Encodable { let until_ts: Int64? }
        struct Resp: Decodable { let kind: String? }
        if paused {
            let _: Resp = try await post("/api/v1/admin/activity/pause", body: PauseBody(until_ts: nil))
        } else {
            let _: Resp = try await post("/api/v1/admin/activity/resume", body: MxrEmptyBody())
        }
    }
}
