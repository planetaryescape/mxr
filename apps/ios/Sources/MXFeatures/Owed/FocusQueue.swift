import Foundation

struct FocusItem: Equatable, Identifiable {
    enum Source: Equatable {
        case owed
        case replyLater
    }

    var id: String { threadID }
    let threadID: String
    let messageID: String
    let accountID: String?
    let sender: String
    let subject: String
    let reason: String
    let source: Source

    static func build(owed: [MxrDeskRow], replyLater: [MxrReplyQueueMessage], accountScope: String?) -> [FocusItem] {
        var items: [FocusItem] = []
        var seen = Set<String>()
        for row in owed where seen.insert(row.thread_id).inserted {
            items.append(FocusItem(
                threadID: row.thread_id,
                messageID: row.message_id,
                accountID: row.account_id,
                sender: row.displayName,
                subject: row.subject,
                reason: owedReason(row),
                source: .owed
            ))
        }
        for message in replyLater {
            if let accountScope, let account = message.account_id, account != accountScope { continue }
            guard seen.insert(message.thread_id).inserted else { continue }
            items.append(FocusItem(
                threadID: message.thread_id,
                messageID: message.id,
                accountID: message.account_id,
                sender: message.senderName,
                subject: message.subject,
                reason: "In your Reply later queue",
                source: .replyLater
            ))
        }
        return items
    }

    private static func owedReason(_ row: MxrDeskRow) -> String {
        let reason = row.reason.trimmingCharacters(in: .whitespaces)
        let lead = reason.isEmpty ? nil : reason.prefix(1).uppercased() + reason.dropFirst()
        let usual = row.usual_seconds.map { "usually \(ModeCount.shortDuration($0))" }
        return ModeText.joined([lead, ModeCount.shortDuration(row.age_seconds), usual]) ?? ""
    }
}

struct FocusSession: Equatable {
    private(set) var items: [String: FocusItem] = [:]
    private(set) var queue: [String] = []
    private(set) var handled: [String] = []
    private(set) var deferred: [String] = []
    private(set) var loaded = false

    var current: FocusItem? { queue.first.flatMap { items[$0] } }
    var total: Int { queue.count + handled.count + deferred.count }
    var done: Int { handled.count }
    var position: Int { min(done + 1, total) }

    mutating func sync(_ incoming: [FocusItem]) {
        var inSource = Set<String>()
        for item in incoming {
            items[item.threadID] = item
            inSource.insert(item.threadID)
        }
        let current = queue.first
        let kept = queue.filter { $0 == current || inSource.contains($0) }
        let known = Set(kept + handled + deferred)
        let arrivals = incoming.map(\.threadID).filter { !known.contains($0) }
        queue = kept + arrivals
        loaded = true
    }

    mutating func skip() {
        guard let current = queue.first else { return }
        let rest = Array(queue.dropFirst())
        if rest.isEmpty {
            queue = []
            deferred.append(current)
        } else {
            queue = rest + [current]
        }
    }

    mutating func revisit() {
        guard !deferred.isEmpty else { return }
        queue += deferred
        deferred = []
    }

    mutating func markHandled(_ threadID: String) {
        guard queue.contains(threadID) else { return }
        queue.removeAll { $0 == threadID }
        handled.append(threadID)
    }

    mutating func restore(_ threadID: String) {
        guard handled.contains(threadID) else { return }
        handled.removeAll { $0 == threadID }
        queue.insert(threadID, at: 0)
    }
}
