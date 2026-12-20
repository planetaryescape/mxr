import SwiftUI

enum InboxShortcut: String, CaseIterable, Identifiable {
    case people, todo, updates, reading, archive, arrivals, inbox

    var id: String { rawValue }

    var title: String {
        switch self {
        case .people: "People"
        case .todo: "To do"
        case .updates: "Updates"
        case .reading: "Reading"
        case .archive: "Archive"
        case .arrivals: "Arrivals"
        case .inbox: "Inbox"
        }
    }

    var glyph: MXGlyph {
        switch self {
        case .people: .messages
        case .todo: .todo
        case .updates: .updates
        case .reading: .reading
        case .archive: .archive
        case .arrivals: .arrivals
        case .inbox: .inbox
        }
    }

    var route: AppRoute {
        switch self {
        case .people: .messages
        case .todo: .todos
        case .updates: .updates
        case .reading: .reading
        case .archive: .archive
        case .arrivals: .arrivals()
        case .inbox: .mailbox(lensKind: "inbox", title: "Inbox")
        }
    }
}

struct InboxLayout: Equatable {
    static let defaultsKey = "mxr.inboxLayout"
    var showsModes: Bool
    var startsByDate: Bool
    private(set) var order: [InboxShortcut]

    init(defaults: UserDefaults) {
        let saved = defaults.dictionary(forKey: Self.defaultsKey)
        showsModes = saved?["showsModes"] as? Bool ?? true
        startsByDate = saved?["startsByDate"] as? Bool ?? false
        let keys = saved?["order"] as? [String] ?? []
        var seen = Set<InboxShortcut>()
        order = (keys.compactMap(InboxShortcut.init(rawValue:)) + InboxShortcut.allCases).filter {
            seen.insert($0).inserted
        }
    }

    func save(to defaults: UserDefaults) {
        defaults.set([
            "showsModes": showsModes,
            "startsByDate": startsByDate,
            "order": order.map(\.rawValue)
        ], forKey: Self.defaultsKey)
    }

    var opensInbox: Bool { !showsModes || startsByDate }
    var tiles: [InboxShortcut] { showsModes ? Array(order.dropLast()) : [] }
    var firstMailbox: InboxShortcut { showsModes ? order.last ?? .inbox : .inbox }

    func path(to route: AppRoute) -> [AppRoute] {
        opensInbox && route == InboxShortcut.inbox.route ? [] : [route]
    }

    func replacesWithInbox(_ route: AppRoute) -> Bool {
        if route == InboxShortcut.inbox.route { return opensInbox }
        return !showsModes && InboxShortcut.allCases.contains { $0.route == route }
    }

    mutating func move(from offsets: IndexSet, to destination: Int) {
        order.move(fromOffsets: offsets, toOffset: destination)
    }

    mutating func putInboxFirst() {
        guard let index = order.firstIndex(of: .inbox) else { return }
        move(from: IndexSet(integer: index), to: 0)
    }

    mutating func resetOrder() {
        order = InboxShortcut.allCases
    }
}
