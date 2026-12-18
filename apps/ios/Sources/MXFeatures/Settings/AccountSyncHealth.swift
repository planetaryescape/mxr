import SwiftUI

enum AccountSyncHealth {
    struct Reading: Equatable {
        let words: String
        let tone: MXTone
        let reason: String?
        let needsSignIn: Bool
        let isFailing: Bool
    }

    static func ago(_ date: Date, now: Date) -> String {
        let seconds = max(0, Int(now.timeIntervalSince(date)))
        if seconds < 60 { return "just now" }
        if seconds < 3_600 { return "\(seconds / 60)m ago" }
        if seconds < 86_400 { return "\(seconds / 3_600)h ago" }
        return "\(seconds / 86_400)d ago"
    }

    static func effectiveHealth(_ account: MxrAccountFreshness, staleAfterSecs: UInt64, now: Date) -> String {
        if account.health == "ok", let lastOK = account.last_sync_ok_at,
           now.timeIntervalSince(lastOK) > Double(staleAfterSecs) {
            return "stale"
        }
        return account.health
    }

    static func reading(_ account: MxrAccountFreshness?, staleAfterSecs: UInt64, now: Date = Date()) -> Reading? {
        guard let account else { return nil }
        let lastOK = account.last_sync_ok_at.map { ago($0, now: now) }
        let retry = retrying(account, now: now)
        let health = effectiveHealth(account, staleAfterSecs: staleAfterSecs, now: now)
        let needsSignIn = account.health == "failing" && account.last_sync_error?.kind == "auth"
        let words: String
        let tone: MXTone
        switch health {
        case "ok":
            words = lastOK.map { "Synced \($0)" } ?? "Synced"
            tone = .secondary
        case "syncing":
            words = "First sync running"
            tone = .secondary
        case "never":
            words = "Not synced yet"
            tone = .cue
        case "stale":
            words = lastOK.map { "Last sync \($0)" } ?? "Not synced yet"
            tone = .cue
        case "paused":
            words = retry.map { "Rate limited, \($0)" } ?? "Rate limited"
            tone = .cue
        case "failing":
            if needsSignIn {
                words = "Signed out"
            } else {
                words = retry.map { "Can't sync, \($0)" } ?? "Can't sync"
            }
            tone = .danger
        default:
            words = health
            tone = .secondary
        }
        return Reading(
            words: words,
            tone: tone,
            reason: plainReason(account, now: now),
            needsSignIn: needsSignIn,
            isFailing: health == "failing" || health == "paused"
        )
    }

    static func plainReason(_ account: MxrAccountFreshness, now: Date) -> String? {
        guard let error = account.last_sync_error else { return nil }
        let label = account.label.isEmpty ? account.account_name : account.label
        let next: String
        if let retry = error.retry_at, retry > now {
            next = " Trying again at \(retry.formatted(date: .omitted, time: .shortened))."
        } else {
            next = ""
        }
        switch error.kind {
        case "rate_limited": return "\(label) asked mxr to slow down.\(next)"
        case "auth": return "\(label) needs you to sign in again."
        case "offline": return "Can't reach \(label).\(next)"
        case "provider": return "\(label) turned the sync down.\(next)"
        case "store": return "mxr couldn't save what it synced.\(next)"
        default: return "Sync is failing.\(next)"
        }
    }

    private static func retrying(_ account: MxrAccountFreshness, now: Date) -> String? {
        if account.sync_in_progress { return "syncing now" }
        guard let retry = account.last_sync_error?.retry_at else { return nil }
        if retry <= now { return "retrying now" }
        return "retrying \(retry.formatted(date: .omitted, time: .shortened))"
    }
}
