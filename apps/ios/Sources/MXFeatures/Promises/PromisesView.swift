import SwiftUI

enum PromiseText {
    static func due(_ commitment: MxrCommitment, now: Date = .now) -> (text: String?, tone: MXTone) {
        guard let due = commitment.by_when else { return (nil, .faint) }
        let day = dayLabel(due, now: now)
        if commitment.date_unverified {
            return ("By \(day)?", .faint)
        }
        if commitment.status == "open" && due < now {
            return ("Overdue, was due \(day)", .danger)
        }
        return ("By \(day)", commitment.status == "open" ? .cue : .faint)
    }

    static func dayLabel(_ date: Date, now: Date = .now, calendar: Calendar = .current) -> String {
        if calendar.isDate(date, inSameDayAs: now) { return "today" }
        if let tomorrow = calendar.date(byAdding: .day, value: 1, to: now), calendar.isDate(date, inSameDayAs: tomorrow) {
            return "tomorrow"
        }
        if calendar.component(.year, from: date) == calendar.component(.year, from: now) {
            return date.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated))
        }
        return date.formatted(.dateTime.day().month(.abbreviated).year())
    }

    static func party(_ commitment: MxrCommitment) -> String? {
        let who = commitment.who_owes.trimmingCharacters(in: .whitespaces)
        if commitment.isYours {
            return commitment.email.isEmpty ? nil : "To \(commitment.email)"
        }
        if !who.isEmpty && who.lowercased() != commitment.email.lowercased() {
            return ModeText.joined([who, commitment.email])
        }
        return commitment.email.isEmpty ? nil : commitment.email
    }

    static func sorted(_ commitments: [MxrCommitment]) -> [MxrCommitment] {
        commitments.sorted { a, b in
            switch (a.by_when, b.by_when) {
            case let (lhs?, rhs?): lhs < rhs
            case (.some, nil): true
            case (nil, .some): false
            case (nil, nil): a.extracted_at > b.extracted_at
            }
        }
    }
}

public struct PromisesView: View {
    enum Status: String, Hashable {
        case open
        case resolved
        case expired
    }

    private struct LoadKey: Hashable {
        let status: Status
        let accountID: String?
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var load: ModeLoad<[MxrCommitment]> = .loading
    @State private var status: Status = .open
    @State private var hidden = ModeHiddenRows()

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: (() -> Void)?

    public init(onNavigate: @escaping (AppRoute) -> Void, onManageAccounts: (() -> Void)? = nil) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
    }

    private var visible: [MxrCommitment] {
        (load.value ?? []).filter { !hidden.contains($0.id) }
    }

    private var yours: [MxrCommitment] { PromiseText.sorted(visible.filter(\.isYours)) }
    private var theirs: [MxrCommitment] { PromiseText.sorted(visible.filter { !$0.isYours }) }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Promises", detail: load.value.map { _ in "\(yours.count) yours · \(theirs.count) theirs" })
                MXSegmentedControl(selection: $status, segments: [
                    MXSegment(.open, title: "Open"),
                    MXSegment(.resolved, title: "Kept"),
                    MXSegment(.expired, title: "Expired")
                ])
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.s)
                .accessibilityIdentifier("promises.status")
                content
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
                Button("Refresh") { Task { await reload() } }
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .task(id: LoadKey(status: status, accountID: store.selectedAccountID)) { await reload(resetting: true) }
    }

    @ViewBuilder
    private var content: some View {
        switch load {
        case .loading:
            MXSkeletonList(isLoading: true, rowCount: 5) { EmptyView() }
        case .failed(let error):
            ModeLoadFailureView(place: "Promises", error: error) { Task { await reload() } }
        case .loaded:
            if visible.isEmpty {
                MXEmptyState(title: emptyTitle, next: emptyNext)
            } else {
                if !yours.isEmpty {
                    MXSectionHeader("You promised", count: yours.count)
                    ForEach(yours) { commitment in promiseRow(commitment) }
                }
                if !theirs.isEmpty {
                    MXSectionHeader("They promised", count: theirs.count)
                    ForEach(theirs) { commitment in promiseRow(commitment) }
                }
            }
        }
    }

    private var emptyTitle: String {
        switch status {
        case .open: "No open promises."
        case .resolved: "No kept promises yet."
        case .expired: "No expired promises."
        }
    }

    private var emptyNext: String {
        "Promises come from what you and others say you will do in mail."
    }

    private func promiseRow(_ commitment: MxrCommitment) -> some View {
        let due = PromiseText.due(commitment)
        let edges = rowEdges(commitment)
        return MXSwipeRow(id: commitment.id, leading: nil, trailing: edges) {
            Button {
                store.litRowID = commitment.id
                onNavigate(.thread(threadID: commitment.thread_id))
            } label: {
                MXRow(
                    primary: commitment.what,
                    secondary: PromiseText.party(commitment),
                    isUnread: commitment.status == "open",
                    isLit: store.litRowID == commitment.id,
                    secondaryLineLimit: 2,
                    status: due.text,
                    statusTone: due.tone,
                    accessibilityLabel: ModeText.joined([commitment.what, PromiseText.party(commitment), due.text])
                ) {
                    MXIcon(commitment.isYours ? .promises : .messages, size: .row)
                        .foregroundStyle(due.tone == .danger ? theme.danger : theme.text2)
                } trail: {
                    if store.isMixingAccounts {
                        MXAccountMark(tag: store.accountTag(for: commitment.account_id), slot: store.accountSlot(for: commitment.account_id))
                    }
                }
            }
            .buttonStyle(.mxRow)
            .accessibilityIdentifier("promises.row.\(commitment.id)")
        }
        .contextMenu {
            Button {
                onNavigate(.thread(threadID: commitment.thread_id))
            } label: {
                Label("Open conversation", systemImage: MXGlyph.messages.systemName)
            }
            MXSwipeActionButtons(leading: nil, trailing: edges)
        }
    }

    private func rowEdges(_ commitment: MxrCommitment) -> MXSwipeEdge? {
        guard commitment.status == "open", store.hasCapability("mail_triage") else { return nil }
        return MXSwipeEdge(short: MXSwipeAction(id: "resolve", title: commitment.isYours ? "Kept" : "Done", glyph: .check, tone: .signal) {
            Task { await resolve(commitment) }
        })
    }

    private func resolve(_ commitment: MxrCommitment) async {
        let id = commitment.id
        let hidden = hidden
        hidden.hide(id)
        if store.isSampleMode {
            ModeFeedback.done(store, "Marked done: \(commitment.what)", glyph: .check) {
                hidden.show(id)
            }
            return
        }
        do {
            try await store.api.resolveCommitment(id: id)
            ModeFeedback.done(store, "Marked done: \(commitment.what)", glyph: .check) {
                do {
                    try await store.api.reopenCommitment(id: id)
                    hidden.show(id)
                } catch {
                    ModeFeedback.failed(store, "Could not reopen \(commitment.what).")
                }
            }
        } catch {
            hidden.show(id)
            ModeFeedback.failed(store, error, "Could not mark it done.")
        }
    }

    private func reload(resetting: Bool = false) async {
        if store.isSampleMode {
            hidden.reset()
            load = .loaded(SampleMailboxProvider.commitments(status: status.rawValue))
            return
        }
        if resetting || load.value == nil { load = .loading }
        do {
            var accountIDs = store.selectedAccountID.map { [$0] } ?? store.accounts.map(\.id)
            if accountIDs.isEmpty {
                accountIDs = try await store.api.fetchAccounts().map(\.id)
            }
            var all: [MxrCommitment] = []
            for accountID in accountIDs {
                all += try await store.api.fetchCommitments(accountID: accountID, status: status.rawValue)
            }
            hidden.reset()
            load = .loaded(all)
        } catch is CancellationError {
            return
        } catch {
            if load.value == nil {
                load = .failed(ModeLoadError(error, isOffline: store.isOffline))
            } else {
                ModeFeedback.failed(store, "Could not refresh Promises.")
            }
        }
    }
}
