import Foundation

public enum SwipeList: String, CaseIterable, Sendable {
    case mail
    case person

    public var title: String {
        switch self {
        case .mail: "Mail rows"
        case .person: "Person rows"
        }
    }

    var defaultsKey: String { "mxr.swipes.\(rawValue)" }

    public var verbs: [SwipeVerb] {
        switch self {
        case .mail: [.none, .read, .star, .done, .snooze]
        case .person: [.none, .read, .pin, .done, .replyLater]
        }
    }

    public var defaultLayout: SwipeLayout {
        switch self {
        case .mail: SwipeLayout(leadingShort: .read, leadingLong: .star, trailingShort: .done, trailingLong: .snooze)
        case .person: SwipeLayout(leadingShort: .read, leadingLong: .pin, trailingShort: .done, trailingLong: .replyLater)
        }
    }
}

public enum SwipeVerb: String, CaseIterable, Sendable, Identifiable {
    case none
    case read
    case star
    case pin
    case done
    case snooze
    case replyLater = "reply_later"

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .none: "None"
        case .read: "Mark read or unread"
        case .star: "Star"
        case .pin: "Pin"
        case .done: "Done here"
        case .snooze: "Snooze"
        case .replyLater: "Reply later"
        }
    }
}

public enum SwipeSlot: Int, CaseIterable, Sendable, Identifiable {
    case leadingShort
    case leadingLong
    case trailingShort
    case trailingLong

    public var id: Int { rawValue }

    public var title: String {
        switch self {
        case .leadingShort: "Right, short"
        case .leadingLong: "Right, long"
        case .trailingShort: "Left, short"
        case .trailingLong: "Left, long"
        }
    }
}

public struct SwipeLayout: Equatable, Sendable {
    public var leadingShort: SwipeVerb
    public var leadingLong: SwipeVerb
    public var trailingShort: SwipeVerb
    public var trailingLong: SwipeVerb

    public init(leadingShort: SwipeVerb, leadingLong: SwipeVerb, trailingShort: SwipeVerb, trailingLong: SwipeVerb) {
        self.leadingShort = leadingShort
        self.leadingLong = leadingLong
        self.trailingShort = trailingShort
        self.trailingLong = trailingLong
    }

    public init(raw: String?, list: SwipeList) {
        let fallback = list.defaultLayout
        let parts = (raw ?? "").split(separator: ",", omittingEmptySubsequences: false).map(String.init)
        func verb(_ slot: SwipeSlot) -> SwipeVerb {
            guard parts.count == SwipeSlot.allCases.count,
                  let verb = SwipeVerb(rawValue: parts[slot.rawValue]),
                  list.verbs.contains(verb) else { return fallback[slot] }
            return verb
        }
        self.init(
            leadingShort: verb(.leadingShort),
            leadingLong: verb(.leadingLong),
            trailingShort: verb(.trailingShort),
            trailingLong: verb(.trailingLong)
        )
    }

    public var raw: String {
        SwipeSlot.allCases.map { self[$0].rawValue }.joined(separator: ",")
    }

    public subscript(slot: SwipeSlot) -> SwipeVerb {
        get {
            switch slot {
            case .leadingShort: leadingShort
            case .leadingLong: leadingLong
            case .trailingShort: trailingShort
            case .trailingLong: trailingLong
            }
        }
        set {
            switch slot {
            case .leadingShort: leadingShort = newValue
            case .leadingLong: leadingLong = newValue
            case .trailingShort: trailingShort = newValue
            case .trailingLong: trailingLong = newValue
            }
        }
    }

    public func edges(_ available: [SwipeVerb: MXSwipeAction]) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        var used = Set<SwipeVerb>()
        func take(_ verb: SwipeVerb) -> MXSwipeAction? {
            guard verb != .none, !used.contains(verb), let action = available[verb] else { return nil }
            used.insert(verb)
            return action
        }
        func edge(_ short: SwipeVerb, _ long: SwipeVerb) -> MXSwipeEdge? {
            let first = take(short)
            let second = take(long)
            guard let primary = first ?? second else { return nil }
            return MXSwipeEdge(short: primary, long: first == nil ? nil : second)
        }
        let leading = edge(leadingShort, leadingLong)
        let trailing = edge(trailingShort, trailingLong)
        return (leading, trailing)
    }
}
