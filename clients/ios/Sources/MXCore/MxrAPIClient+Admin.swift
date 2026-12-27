import Foundation
import MxrCore

extension MxrAPIClient {
    public func fetchJobs() async throws -> [MxrJob] {
        let env: MxrJobsEnvelope = try await get("/api/v1/mail/jobs")
        return env.jobs
    }

    public func fetchAdminStatusFull() async throws -> MxrAdminStatusFull {
        try await get("/api/v1/admin/status")
    }

    public func fetchDoctorReport() async throws -> MxrAdminDoctorReport {
        let env: MxrAdminDoctorEnvelope = try await get("/api/v1/admin/diagnostics")
        return env.report
    }

    public func fetchBugReport() async throws -> String {
        let env: MxrAdminBugReport = try await get("/api/v1/admin/diagnostics/bug-report")
        return env.content
    }

    public func fetchLogLines(limit: Int = 200, level: String? = nil, search: String? = nil) async throws -> [String] {
        var query = [URLQueryItem(name: "limit", value: String(limit))]
        if let level, !level.isEmpty { query.append(URLQueryItem(name: "level", value: level)) }
        if let search, !search.isEmpty { query.append(URLQueryItem(name: "search", value: search)) }
        let env: MxrAdminLogLinesEnvelope = try await get("/api/v1/admin/logs", query: query)
        return env.lines
    }

    public func fetchEvents(limit: Int = 50, offset: Int = 0, level: String? = nil, category: String? = nil, since: Int64? = nil) async throws -> [MxrAdminEventEntry] {
        var query = [
            URLQueryItem(name: "limit", value: String(limit)),
            URLQueryItem(name: "offset", value: String(offset))
        ]
        if let level, !level.isEmpty { query.append(URLQueryItem(name: "level", value: level)) }
        if let category, !category.isEmpty { query.append(URLQueryItem(name: "category", value: category)) }
        if let since { query.append(URLQueryItem(name: "since", value: String(since))) }
        let env: MxrAdminEventsEnvelope = try await get("/api/v1/admin/events", query: query)
        return env.entries
    }

    public func fetchInvites(accountID: String? = nil, limit: Int = 200) async throws -> [MxrInvite] {
        var query = [URLQueryItem(name: "limit", value: String(limit))]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrInvitesEnvelope = try await get("/api/v1/mail/invites", query: query)
        return env.invites
    }

    public func fetchCalendarEvents(
        accountID: String? = nil,
        limit: Int = 200,
        sinceUTC: Int64? = nil
    ) async throws -> [MxrCalendarEvent] {
        do {
            return try await sdkClient.fetchCalendarEvents(
                accountID: accountID,
                limit: limit,
                sinceUTC: sinceUTC
            )
        } catch let error as MxrError {
            throw MxrAPIError(sdkError: error)
        }
    }

    public func fetchCalDavEvents(
        startUTC: Int64? = nil,
        endUTC: Int64? = nil,
        limit: Int = 200
    ) async throws -> MxrCalDavEventsResponse {
        do {
            return try await sdkClient.listCalDavEvents(
                startUTC: startUTC,
                endUTC: endUTC,
                limit: limit
            )
        } catch let error as MxrError {
            throw MxrAPIError(sdkError: error)
        }
    }

    public func exportCalendarIcs(messageID: String) async throws -> MxrCalendarIcsResponse {
        do {
            return try await sdkClient.exportCalendarIcs(messageID: messageID)
        } catch let error as MxrError {
            throw MxrAPIError(sdkError: error)
        }
    }

    public func previewInviteReply(messageID: String, action: MxrInviteAction) async throws -> MxrInviteReplyPreview {
        let resp = try await sendInviteReply(messageID: messageID, action: action, dryRun: true)
        guard let preview = resp.preview else {
            throw MxrAPIError.decodingFailed("The server sent no preview for this reply.")
        }
        return preview
    }

    public func commitInviteReply(messageID: String, action: MxrInviteAction) async throws {
        _ = try await sendInviteReply(messageID: messageID, action: action, dryRun: false)
    }

    private func sendInviteReply(messageID: String, action: MxrInviteAction, dryRun: Bool) async throws -> MxrInviteReplyResponse {
        struct Body: Encodable {
            let message_id: String
            let action: String
            let dry_run: Bool
        }
        return try await post(
            "/api/v1/mail/actions/invite/reply",
            body: Body(message_id: messageID, action: action.rawValue, dry_run: dryRun)
        )
    }

    public func fetchRecoveryStatus() async throws -> MxrRecoveryStatus {
        let env: MxrRecoveryStatusEnvelope = try await get("/api/v1/mail/recovery/status")
        return env.recovery
    }

    public func activateRecovery(expected: MxrWorkspaceIdentity, sourceOwnerStopped: Bool, confirm: Bool) async throws -> MxrRecoveryAction {
        struct Body: Encodable {
            let expected_workspace: MxrWorkspaceIdentity
            let source_owner_stopped: Bool
            let confirm: Bool
        }
        let env: MxrRecoveryActionEnvelope = try await post(
            "/api/v1/mail/recovery/activate",
            body: Body(expected_workspace: expected, source_owner_stopped: sourceOwnerStopped, confirm: confirm)
        )
        return env.action
    }

    public func prepareRecoveredDraft(expected: MxrWorkspaceIdentity, draftID: String, expectedRevision: Int64, confirm: Bool) async throws -> MxrRecoveryAction {
        struct Body: Encodable {
            let expected_workspace: MxrWorkspaceIdentity
            let draft_id: String
            let expected_revision: Int64
            let confirm: Bool
        }
        let env: MxrRecoveryActionEnvelope = try await post(
            "/api/v1/mail/recovery/prepare-draft",
            body: Body(expected_workspace: expected, draft_id: draftID, expected_revision: expectedRevision, confirm: confirm)
        )
        return env.action
    }
}

public extension MxrAPIError {
    var isWorkspaceConflict: Bool {
        switch self {
        case .workspaceConflict: return true
        case .serverError(_, let code, _): return code == "workspace_conflict" || code == "workspace_owner_required"
        default: return false
        }
    }
}
