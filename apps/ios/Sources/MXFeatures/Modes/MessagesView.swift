import SwiftUI

public struct MessagesView: View {
    private enum Turn: String, CaseIterable, Hashable {
        case needsAttention
        case mine
        case theirs
        case all

        var title: String {
            switch self {
            case .needsAttention: "Needs attention"
            case .mine: "Your turn"
            case .theirs: "Waiting on them"
            case .all: "Everyone"
            }
        }

        var query: String? {
            switch self {
            case .needsAttention: nil
            case .mine: "mine"
            case .theirs: "theirs"
            case .all: "all"
            }
        }
    }

    private struct FilterKey: Hashable {
        let turn: Turn
        let unread: Bool
        let pastPace: Bool
        let accountID: String?
        let generatedAt: Date?

        var isActive: Bool { turn != .needsAttention || unread || pastPace }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var screen = ModeScreenState()
    @State private var turn: Turn = .needsAttention
    @State private var unreadOnly = false
    @State private var pastPaceOnly = false
    @State private var filtered: MxrMessagesData?
    @State private var filterFailed = false
    @State private var quietFolded = true
    @State private var showsScreening = false
    @State private var showsAbout = false

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: () -> Void

    public init(onNavigate: @escaping (AppRoute) -> Void, onManageAccounts: @escaping () -> Void = {}) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
    }

    private var filterKey: FilterKey {
        FilterKey(
            turn: turn,
            unread: unreadOnly,
            pastPace: pastPaceOnly,
            accountID: store.selectedAccountID,
            generatedAt: store.messagesData?.generated_at
        )
    }

    private var shown: MxrMessagesData? {
        filterKey.isActive ? filtered : store.messagesData
    }

    private var newSenders: [MxrNotSureItem] {
        var seen = Set<String>()
        return (store.arrivalsData?.not_sure ?? []).filter { item in
            seen.insert(item.sender_email.lowercased()).inserted
        }
    }

    private var headerDetail: String? {
        guard let data = store.messagesData else { return nil }
        return "\(data.row_count) \(data.row_count == 1 ? "person" : "people") · \(data.your_turn.count) your turn"
    }

    public var body: some View {
        @Bindable var sheets = screen
        let actions = ModeActions(store: store)
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Messages", detail: headerDetail)
                filterBar
                if filterKey.isActive {
                    filterSummary
                }
                if !newSenders.isEmpty && !filterKey.isActive {
                    newSendersRow
                }
                if let data = shown {
                    sections(data, actions: actions)
                } else if filterKey.isActive && filterFailed {
                    MXErrorState(
                        title: "Could not filter Messages.",
                        stillWorks: "The full list still works.",
                        fixTitle: "Clear filters",
                        onFix: clearFilters
                    )
                } else {
                    MXSkeletonList(isLoading: true, rowCount: 8) { EmptyView() }
                }
            }
            .padding(.bottom, 140)
            .environment(swipeCoordinator)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .refreshable { await store.triggerServerSync() }
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ModeRootToolbar(onManageAccounts: onManageAccounts) {
                Button("Sync now") { Task { await store.triggerServerSync() } }
                if !newSenders.isEmpty {
                    Button("Sort new senders") { showsScreening = true }
                }
                Button("Arrivals") { onNavigate(.arrivals(initialTab: "since")) }
                if filterKey.isActive {
                    Button("Clear filters", action: clearFilters)
                }
                Button("About this page") { showsAbout = true }
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .mxLowTideWork(place: "messages", hasWork: !(store.messagesData?.your_turn.isEmpty ?? true))
        .task(id: filterKey) { await loadFiltered() }
        .onChange(of: store.messagesData?.generated_at) { _, _ in
            screen.hiddenIDs.removeAll()
        }
        .sheet(isPresented: $showsScreening) {
            NewSenderScreeningSheet(senders: newSenders)
        }
        .sheet(item: $sheets.moveTarget) { target in
            MoveToModeSheet(
                messageID: target.messageID,
                senderLabel: target.senderLabel,
                subjectLabel: target.subjectLabel,
                initialSenderRule: target.senderRule
            )
        }
        .alert("About this page", isPresented: $showsAbout) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(aboutText)
        }
    }

    private var aboutText: String {
        let header = store.messagesData?.header.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return header.isEmpty ? "People you write with, one row per person. Reply, acknowledge or mark done here." : header
    }

    private var filterBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: MXSpace.s) {
                Menu {
                    Picker("Show", selection: $turn) {
                        ForEach(Turn.allCases, id: \.self) { option in
                            Text(option.title).tag(option)
                        }
                    }
                } label: {
                    MXFilterChipLabel(title: turn.title, isOn: turn != .needsAttention, glyph: .chevronDown)
                }
                .accessibilityLabel("Show: \(turn.title)")
                MXFilterChip("Unread", isOn: unreadOnly) { unreadOnly.toggle() }
                MXFilterChip("Past your pace", isOn: pastPaceOnly) { pastPaceOnly.toggle() }
            }
            .padding(.horizontal, MXSpace.pageX)
        }
        .padding(.top, MXSpace.s)
    }

    @ViewBuilder
    private var filterSummary: some View {
        let needAttention = store.messagesData?.your_turn.count ?? 0
        HStack(spacing: MXSpace.xs) {
            if let filtered {
                Text("\(visibleCount(filtered)) shown · \(needAttention) need attention ·")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
            }
            Button("Clear filters", action: clearFilters)
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
            Spacer(minLength: 0)
        }
        .padding(.horizontal, MXSpace.pageX)
    }

    private var newSendersRow: some View {
        Button {
            showsScreening = true
        } label: {
            HStack(spacing: MXSpace.xs) {
                Text("New senders")
                    .mxFont(.eyebrow)
                    .foregroundStyle(theme.cue)
                Text("· \(newSenders.count)")
                    .mxFont(.eyebrow)
                    .foregroundStyle(theme.text3)
                Spacer(minLength: MXSpace.s)
                MXIcon(.chevronRight, size: .meta)
                    .foregroundStyle(theme.text3)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, MXSpace.rowX)
            .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .padding(.top, MXSpace.m)
        .accessibilityLabel("\(newSenders.count) new senders to sort")
    }

    @ViewBuilder
    private func sections(_ data: MxrMessagesData, actions: ModeActions) -> some View {
        let yourTurn = visible(data.your_turn)
        let pinned = visible(data.pinned)
        let recent = visible(data.recent)
        let quiet = visible(data.quiet)
        if yourTurn.isEmpty && !filterKey.isActive {
            MXEmptyState(
                title: emptyTitle(data),
                next: emptyNext,
                lowTidePlace: "messages"
            )
        }
        if !yourTurn.isEmpty {
            MXSectionHeader("Your turn")
            ForEach(yourTurn) { row in personRow(row, actions: actions) }
        }
        if !pinned.isEmpty {
            MXSectionHeader("Pinned")
            ForEach(pinned) { row in personRow(row, actions: actions) }
        }
        if !recent.isEmpty {
            let more = Int(data.recent_total) - recent.count
            MXSectionHeader("Recent", detail: more > 0 ? "\(more) more" : nil)
            ForEach(recent) { row in personRow(row, actions: actions) }
        }
        if !quiet.isEmpty {
            MXSectionHeader(
                "Quiet",
                count: max(Int(data.quiet_total), quiet.count),
                isFolded: quietFolded
            ) {
                withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) { quietFolded.toggle() }
            }
            if !quietFolded {
                ForEach(quiet) { row in personRow(row, actions: actions) }
            }
        }
        if filterKey.isActive && yourTurn.isEmpty && pinned.isEmpty && recent.isEmpty && quiet.isEmpty {
            MXEmptyState(title: "No one matches these filters.", next: "Clear filters to see everyone who needs you.")
        }
    }

    private func emptyTitle(_ data: MxrMessagesData) -> String {
        if let empty = data.empty_state, !empty.isEmpty { return empty }
        return "Messages is clear."
    }

    private var emptyNext: String? {
        let todo = (store.todosData?.now.count ?? 0)
        if todo > 0 { return "Next: \(todo) in To do." }
        if let reading = store.nowData?.not_now, !reading.isEmpty { return reading }
        return nil
    }

    private func visible(_ rows: [MxrMessagesRow]) -> [MxrMessagesRow] {
        rows.filter { !screen.hiddenIDs.contains($0.id) }
    }

    private func visibleCount(_ data: MxrMessagesData) -> Int {
        visible(data.your_turn).count + visible(data.pinned).count + visible(data.recent).count + visible(data.quiet).count
    }

    private func secondaryLine(_ row: MxrMessagesRow) -> String? {
        if let draft = row.draft {
            return draft.text
        }
        if let preview = row.preview, !preview.text.isEmpty {
            return "\u{201C}\(preview.text)\u{201D}"
        }
        return row.topics.first?.subject
    }

    private func personRow(_ row: MxrMessagesRow, actions: ModeActions) -> some View {
        let edges = rowEdges(row, actions: actions)
        let time = MXDate.compact(row.last_at)
        let groupCount = row.kind == "group" ? Int(row.topics.first?.message_count ?? 0) : nil
        return MXSwipeRow(id: row.id, leading: edges.leading, trailing: edges.trailing) {
            Button {
                store.litRowID = row.id
                onNavigate(.person(
                    personKey: row.person?.id ?? row.id,
                    accountID: row.account_id,
                    initialTopicID: row.primaryThreadID
                ))
            } label: {
                MXRow(
                    primary: row.title,
                    secondary: secondaryLine(row),
                    isUnread: row.unread,
                    isLit: store.litRowID == row.id,
                    count: groupCount,
                    hasDraft: row.draft != nil,
                    accessibilityLabel: ModeText.joined([
                        row.title,
                        row.unread ? "Unread" : nil,
                        row.draft != nil ? "Draft" : nil,
                        secondaryLine(row),
                        time,
                        row.your_turn ? "Your turn" : nil,
                        row.pace_label
                    ])
                ) {
                    MXAvatar(name: row.title)
                } trail: {
                    if row.pinned {
                        MXIcon(.pinned, size: .meta)
                            .foregroundStyle(theme.text3)
                    }
                    if store.isMixingAccounts {
                        MXAccountMark(tag: store.accountTag(for: row.account_id), slot: store.accountSlot(for: row.account_id))
                    }
                    MXRowTime(time, tone: row.overdue ? .cue : .faint)
                }
            }
            .buttonStyle(.mxRow)
        }
        .contextMenu {
            MXSwipeActionButtons(leading: edges.leading, trailing: edges.trailing)
            if let messageID = row.preview?.message_id ?? row.topics.first?.reply_to_message_id {
                Button {
                    screen.moveTarget = ModeMoveTarget(
                        messageID: messageID,
                        senderLabel: row.title,
                        subjectLabel: row.topics.first?.subject ?? row.title,
                        senderRule: false
                    )
                } label: {
                    Label("Move email…", systemImage: MXGlyph.move.systemName)
                }
            }
        }
    }

    private func rowEdges(_ row: MxrMessagesRow, actions: ModeActions) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        guard actions.canTriage else { return (nil, nil) }
        let store = self.store
        let screen = self.screen
        let messageIDs = row.topics.flatMap(\.message_ids)
        let label = row.topics.first?.subject ?? row.title
        var read: MXSwipeAction?
        if !messageIDs.isEmpty {
            read = MXSwipeAction(
                id: "read",
                title: row.unread ? "Mark read" : "Mark unread",
                glyph: row.unread ? .read : .unread,
                tone: .neutral,
                removesRow: false
            ) {
                Task { await store.toggleRead(messageIDs: messageIDs, read: row.unread) }
            }
        }
        var pin: MXSwipeAction?
        if let email = row.person?.addresses.first, !email.isEmpty {
            let accountID = row.account_id
            let pinned = row.pinned
            let name = row.person?.name ?? row.title
            pin = MXSwipeAction(
                id: "pin",
                title: pinned ? "Unpin" : "Pin",
                glyph: pinned ? .pinned : .pin,
                tone: .cue,
                removesRow: false
            ) {
                Task { await store.togglePersonPinned(accountID: accountID, email: email, pinned: !pinned, name: name) }
            }
        }
        var leading: MXSwipeEdge?
        if let read {
            leading = MXSwipeEdge(short: read, long: pin)
        } else if let pin {
            leading = MXSwipeEdge(short: pin)
        }
        guard let threadID = row.primaryThreadID else { return (leading, nil) }
        let done = MXSwipeAction(id: "done", title: "Done here", glyph: .doneHere, tone: .signal) {
            Task { await store.markModeDone(mode: "messages", threadID: threadID, label: label) }
        }
        var later: MXSwipeAction?
        if let replyTo = row.topics.first?.reply_to_message_id, !replyTo.isEmpty {
            let rowID = row.id
            later = MXSwipeAction(id: "reply-later", title: "Reply later", glyph: .replyLater, tone: .cue) {
                screen.hide(rowID)
                Task {
                    let ok = await actions.replyLater(messageID: replyTo, label: label)
                    if !ok { screen.unhide(rowID) }
                }
            }
        }
        return (leading, MXSwipeEdge(short: done, long: later))
    }

    private func clearFilters() {
        turn = .needsAttention
        unreadOnly = false
        pastPaceOnly = false
    }

    private func loadFiltered() async {
        let key = filterKey
        guard key.isActive else {
            filtered = nil
            filterFailed = false
            return
        }
        if store.isSampleMode {
            filtered = sampleFiltered(key)
            filterFailed = false
            return
        }
        do {
            let data = try await store.api.fetchMessages(
                accountID: key.accountID,
                turn: key.turn.query,
                unread: key.unread,
                pastPace: key.pastPace
            )
            guard key == filterKey else { return }
            filtered = data
            filterFailed = false
        } catch is CancellationError {
            return
        } catch {
            guard key == filterKey else { return }
            filtered = nil
            filterFailed = true
        }
    }

    private func sampleFiltered(_ key: FilterKey) -> MxrMessagesData? {
        guard let base = store.messagesData else { return nil }
        func keep(_ row: MxrMessagesRow) -> Bool {
            switch key.turn {
            case .mine where !row.your_turn: return false
            case .theirs where row.your_turn: return false
            default: break
            }
            if key.unread && !row.unread { return false }
            if key.pastPace && !row.overdue { return false }
            return true
        }
        let attention = key.turn == .needsAttention || key.turn == .mine
        let yourTurn = base.your_turn.filter(keep)
        let pinned = attention ? [] : base.pinned.filter(keep)
        let recent = attention ? [] : base.recent.filter(keep)
        let quiet = attention ? [] : base.quiet.filter(keep)
        return MxrMessagesData(
            generated_at: base.generated_at,
            header: base.header,
            your_turn: yourTurn,
            your_turn_split: base.your_turn_split,
            pinned: pinned,
            recent: recent,
            quiet: quiet,
            recent_total: UInt32(recent.count),
            quiet_total: UInt32(quiet.count),
            matched: UInt32(yourTurn.count + pinned.count + recent.count + quiet.count),
            row_count: base.row_count,
            thread_count: base.thread_count,
            empty_state: base.empty_state,
            merge_suggestion_count: base.merge_suggestion_count
        )
    }
}
