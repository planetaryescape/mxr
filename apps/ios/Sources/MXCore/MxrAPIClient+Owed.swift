import Foundation

extension MxrAPIClient {
    public static let deskFullLaneLimit = 5000

    public func fetchDesk(accountID: String? = nil, laneLimit: Int = 200) async throws -> MxrDeskData {
        var query = [URLQueryItem(name: "lane_limit", value: String(laneLimit))]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        return try await get("/api/v1/mail/desk", query: query)
    }

    public func markDeskDone(items: [MxrDeskDoneItem], dryRun: Bool = false) async throws -> MxrDeskDoneResult {
        struct Body: Encodable {
            let items: [MxrDeskDoneItem]
            let dry_run: Bool
        }
        return try await post("/api/v1/mail/desk/done", body: Body(items: items, dry_run: dryRun))
    }

    public func deferDeskThreads(threadIDs: [String], until: Date, dryRun: Bool = false) async throws -> MxrThreadsDeferred {
        struct Body: Encodable {
            let thread_ids: [String]
            let until: Date
            let dry_run: Bool
        }
        return try await post("/api/v1/mail/desk/later", body: Body(thread_ids: threadIDs, until: until, dry_run: dryRun))
    }

    public func fetchReplyQueue() async throws -> [MxrReplyQueueMessage] {
        let env: MxrReplyQueueEnvelope = try await get("/api/v1/mail/reply-later")
        return env.messages
    }
}
