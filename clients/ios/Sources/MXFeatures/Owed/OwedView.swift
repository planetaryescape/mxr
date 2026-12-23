import SwiftUI

enum OwedText {
    static func waitingLine(_ row: MxrDeskRow) -> String {
        let age = ModeCount.shortDuration(row.age_seconds)
        if row.lane == "waiting" {
            let base = "Waiting on them \(age)"
            guard let usual = row.usual_seconds else { return base }
            return "\(base); they usually reply within \(ModeCount.shortDuration(usual))"
        }
        let base = "Waiting \(age)"
        guard let usual = row.usual_seconds else { return base }
        return "\(base); you usually reply within \(ModeCount.shortDuration(usual))"
    }
}

@MainActor
struct OwedRowActions {
    let store: AppStore

    var canTriage: Bool { store.hasCapability("mail_triage") }
    var canSend: Bool { store.hasCapability("mail_send") }

    func reply(_ row: MxrDeskRow) {
        MXHaptics.shared.screeningChoice()
        store.activeCompose = ComposeTrigger(kind: "reply", messageID: row.message_id, threadID: row.thread_id)
    }

    func done(_ row: MxrDeskRow, onUndone: @escaping @MainActor @Sendable () -> Void) async -> Bool {
        await done(items: [MxrDeskDoneItem(row: row)], label: row.subject.isEmpty ? row.displayName : row.subject, onUndone: onUndone)
    }

    func done(items: [MxrDeskDoneItem], label: String, onUndone: @escaping @MainActor @Sendable () -> Void) async -> Bool {
        if store.isSampleMode {
            ModeFeedback.done(store, "Done: \(label)", glyph: .doneHere) { onUndone() }
            return true
        }
        do {
            let result = try await store.api.markDeskDone(items: items)
            if let failure = result.failures.first, result.failures.count == result.items.count {
                ModeFeedback.failed(store, failure.error ?? "Could not mark it done.")
                return false
            }
            let store = store
            if let mutationID = result.mutation_id {
                ModeFeedback.done(store, "Done: \(label)", glyph: .doneHere) {
                    do {
                        try await store.api.undoMutation(mutationID: mutationID)
                        onUndone()
                    } catch {
                        ModeFeedback.failed(store, error, "Could not undo.")
                    }
                }
            } else {
                ModeFeedback.done(store, "Done: \(label)", glyph: .doneHere)
            }
            return true
        } catch {
            ModeFeedback.failed(store, error, "Could not mark \(label) done.")
            return false
        }
    }

    func later(threadIDs: [String], until date: Date, label: String, whenLabel: String, onUndone: @escaping @MainActor @Sendable () -> Void) async -> Bool {
        if store.isSampleMode {
            ModeFeedback.done(store, "Back \(whenLabel): \(label)", glyph: .snooze) { onUndone() }
            return true
        }
        do {
            let result = try await store.api.deferDeskThreads(threadIDs: threadIDs, until: date)
            let store = store
            if let mutationID = result.mutation_id {
                ModeFeedback.done(store, "Back \(whenLabel): \(label)", glyph: .snooze) {
                    do {
                        try await store.api.undoMutation(mutationID: mutationID)
                        onUndone()
                    } catch {
                        ModeFeedback.failed(store, error, "Could not undo.")
                    }
                }
            } else {
                ModeFeedback.done(store, "Back \(whenLabel): \(label)", glyph: .snooze)
            }
            return true
        } catch {
            ModeFeedback.failed(store, error, "Could not put \(label) off.")
            return false
        }
    }
}

public struct OwedView: View {
    enum Side: Hashable {
        case youOwe
        case waiting
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var load: ModeLoad<MxrDeskData> = .loading
    @State private var side: Side = .youOwe
    @State private var hidden = ModeHiddenRows()
    @State private var laterRow: MxrDeskRow?

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: (() -> Void)?

    public init(onNavigate: @escaping (AppRoute) -> Void, onManageAccounts: (() -> Void)? = nil) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
    }

    private var rows: [MxrDeskRow] {
        guard let desk = load.value else { return [] }
        let lane = side == .youOwe ? desk.owed : desk.waiting
        return lane.rows.filter { !hidden.contains($0.thread_id) }
    }

    private var headerDetail: String? {
        guard let desk = load.value else { return nil }
        return "\(desk.owed.total) you owe · \(desk.waiting.total) waiting on others"
    }

    public var body: some View {
        let actions = OwedRowActions(store: store)
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Owed", detail: headerDetail)
                MXSegmentedControl(selection: $side, segments: [
                    MXSegment(.youOwe, title: "You owe"),
                    MXSegment(.waiting, title: "Waiting on them")
                ])
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.s)
                .accessibilityIdentifier("owed.side")
                content(actions: actions)
            }
            .padding(.bottom, 140)
            .environment(swipeCoordinator)
        }
        .mxReturnedRow()
        .background(theme.inkDesk.ignoresSafeArea())
        .refreshable { await reload() }
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ModeRootToolbar(onManageAccounts: onManageAccounts) {
                Button("Focus and reply") { onNavigate(.focus) }
                Button("Promises") { onNavigate(.promises) }
                Button("Refresh") { Task { await reload() } }
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .task(id: store.selectedAccountID) { await reload() }
        .sheet(item: $laterRow) { row in
            SnoozeScheduleSheet(title: "When should this come back?", actionLabel: "Not now") { date, label in
                Task { await putOff(row, until: date, label: label, actions: actions) }
            }
        }
    }

    @ViewBuilder
    private func content(actions: OwedRowActions) -> some View {
        switch load {
        case .loading:
            MXSkeletonList(isLoading: true, rowCount: 6) { EmptyView() }
        case .failed(let error):
            ModeLoadFailureView(place: "Owed", error: error) { Task { await reload() } }
        case .loaded(let desk):
            if rows.isEmpty {
                emptyState(desk)
            } else {
                MXSectionHeader(side == .youOwe ? "Most overdue first" : "Longest wait first", count: rows.count)
                ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
                    owedRow(row, index: index, actions: actions)
                }
                let lane = side == .youOwe ? desk.owed : desk.waiting
                let notShown = Int(lane.total) - lane.rows.count
                if notShown > 0 {
                    Text("\(notShown) more not shown.")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.top, MXSpace.m)
                }
            }
        }
    }

    @ViewBuilder
    private func emptyState(_ desk: MxrDeskData) -> some View {
        if side == .youOwe {
            let others = Int(desk.people.others)
            MXEmptyState(
                title: "You don't owe anyone you write with a reply.",
                next: others > 0
                    ? "\(ModeCount.plural(others, "other")) who wrote to you \(others == 1 ? "is" : "are") in Messages."
                    : "Threads where someone is waiting on you show up here, most overdue first.",
                lowTidePlace: "owed"
            )
        } else {
            MXEmptyState(
                title: "Nobody owes you a reply.",
                next: "Threads where you wrote last show up here until they answer."
            )
        }
    }

    private func owedRow(_ row: MxrDeskRow, index: Int, actions: OwedRowActions) -> some View {
        let edges = rowEdges(row, actions: actions)
        let ids = rows.map(\.thread_id)
        let rowID = row.thread_id
        return MXSwipeRow(id: rowID, leading: edges.leading, trailing: edges.trailing) {
            Button {
                store.litRowID = rowID
                onNavigate(.thread(threadID: rowID, listThreadIDs: ids, index: index))
            } label: {
                MXRow(
                    primary: row.displayName,
                    secondary: row.subject.isEmpty ? "(no subject)" : row.subject,
                    isUnread: row.unread,
                    isLit: store.litRowID == rowID,
                    status: OwedText.waitingLine(row),
                    statusTone: row.overdue ? .cue : .secondary,
                    accessibilityLabel: ModeText.joined([
                        row.displayName,
                        row.subject,
                        OwedText.waitingLine(row),
                        row.overdue ? "Past the usual pace" : nil
                    ])
                ) {
                    MXAvatar(name: row.displayName)
                } trail: {
                    if store.isMixingAccounts {
                        MXAccountMark(tag: store.accountTag(for: row.account_id), slot: store.accountSlot(for: row.account_id))
                    }
                    MXRowTime(MXDate.compact(row.since), tone: row.overdue ? .cue : .faint)
                }
            }
            .buttonStyle(.mxRow)
            .accessibilityIdentifier("owed.row.\(rowID)")
        }
        .contextMenu {
            MXSwipeActionButtons(leading: edges.leading, trailing: edges.trailing)
        }
    }

    private func rowEdges(_ row: MxrDeskRow, actions: OwedRowActions) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        var leading: MXSwipeEdge?
        if actions.canSend {
            let title = row.lane == "waiting" ? "Follow up" : "Reply"
            leading = MXSwipeEdge(short: MXSwipeAction(id: "reply", title: title, glyph: .reply, tone: .signal, opensSheet: true, removesRow: false) {
                actions.reply(row)
            })
        }
        guard actions.canTriage else { return (leading, nil) }
        let done = MXSwipeAction(id: "done", title: "Done", glyph: .doneHere, tone: .signal) {
            Task { await markDone(row, actions: actions) }
        }
        let later = MXSwipeAction(id: "later", title: "Not now", glyph: .snooze, tone: .cue, opensSheet: true) {
            laterRow = row
        }
        return (leading, MXSwipeEdge(short: done, long: later))
    }

    private func markDone(_ row: MxrDeskRow, actions: OwedRowActions) async {
        let id = row.thread_id
        let hidden = hidden
        hidden.hide(id)
        let ok = await actions.done(row) { hidden.show(id) }
        if !ok { hidden.show(id) }
    }

    private func putOff(_ row: MxrDeskRow, until date: Date, label: String, actions: OwedRowActions) async {
        let id = row.thread_id
        let hidden = hidden
        hidden.hide(id)
        let ok = await actions.later(
            threadIDs: [id],
            until: date,
            label: row.subject.isEmpty ? row.displayName : row.subject,
            whenLabel: label
        ) { hidden.show(id) }
        if !ok { hidden.show(id) }
    }

    private func reload() async {
        if store.isSampleMode {
            load = .loaded(SampleMailboxProvider.desk())
            return
        }
        if load.value == nil { load = .loading }
        do {
            let desk = try await store.api.fetchDesk(accountID: store.selectedAccountID, laneLimit: 200)
            hidden.reset()
            load = .loaded(desk)
        } catch is CancellationError {
            return
        } catch {
            if load.value == nil {
                load = .failed(ModeLoadError(error, isOffline: store.isOffline))
            } else {
                ModeFeedback.failed(store, "Could not refresh Owed.")
            }
        }
    }
}
