import SwiftUI

public struct NowView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxDensity) private var density
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var screen = ModeScreenState()
    @State private var showsAbout = false

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: () -> Void

    public init(onNavigate: @escaping (AppRoute) -> Void, onManageAccounts: @escaping () -> Void = {}) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
    }

    public var body: some View {
        @Bindable var sheets = screen
        let actions = ModeActions(store: store)
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Now")
                if let now = store.nowData {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        header(now)
                        if hasWork(now) {
                            peopleSection(now, actions: actions)
                            dueSection(now, actions: actions)
                        } else {
                            MXEmptyState(
                                title: "Nothing needs you right now.",
                                next: emptyNext(now),
                                lowTidePlace: "now"
                            )
                        }
                        updatesSection(now)
                        readingSection(now)
                        notNowLine(now)
                    }
                    .padding(.bottom, 140)
                    .environment(swipeCoordinator)
                } else {
                    MXSkeletonList(isLoading: true, rowCount: 6) { EmptyView() }
                }
            }
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .refreshable { await store.triggerServerSync() }
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ModeRootToolbar(onManageAccounts: onManageAccounts) {
                Button("Sync now") { Task { await store.triggerServerSync() } }
                Button("Arrivals") { onNavigate(.arrivals(initialTab: "since")) }
                Button("Sync status") { store.showSyncSheet = true }
                Button("About this page") { showsAbout = true }
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .mxLowTideWork(place: "now", hasWork: store.nowData.map(hasWork) ?? false)
        .sheet(item: $sheets.snoozeRow) { row in
            SnoozeScheduleSheet(title: "Snooze until when?", actionLabel: "Snooze") { date, label in
                Task {
                    await store.snooze(
                        messageID: row.message_id,
                        threadID: row.thread_id,
                        until: ModeText.iso(date),
                        label: label
                    )
                }
            }
        }
        .sheet(item: $sheets.scheduleTodo) { todo in
            SnoozeScheduleSheet { date, label in
                Task { await actions.scheduleTodo(todo, at: date, label: label) }
            }
        }
        .alert("About this page", isPresented: $showsAbout) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(aboutText)
        }
    }

    private var aboutText: String {
        let header = store.nowData?.header.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return header.isEmpty ? "The few things across your modes that need you today." : header
    }

    private func hasWork(_ now: MxrNowData) -> Bool {
        !now.people.rows.isEmpty || !now.due_soon.todos.isEmpty
    }

    private func emptyNext(_ now: MxrNowData) -> String? {
        if let empty = now.empty_state, !empty.isEmpty { return empty }
        if let notNow = now.not_now, !notNow.isEmpty { return notNow }
        return nil
    }

    @ViewBuilder
    private func header(_ now: MxrNowData) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            if !now.headline.isEmpty {
                Text(now.headline)
                    .mxFont(.heading)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
            }
            if let arrivals = store.arrivalsData, arrivals.total > 0, !arrivals.line.isEmpty {
                Button {
                    onNavigate(.arrivals(initialTab: "since"))
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                        Text(arrivals.line)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .multilineTextAlignment(.leading)
                            .fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: MXSpace.s)
                        MXIcon(.chevronRight, size: .meta)
                            .foregroundStyle(theme.text3)
                            .accessibilityHidden(true)
                    }
                    .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.mxRow)
                .accessibilityHint("Opens Arrivals")
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.l)
    }

    @ViewBuilder
    private func peopleSection(_ now: MxrNowData, actions: ModeActions) -> some View {
        let rows = now.people.rows
        if !rows.isEmpty {
            let more = Int(now.people.total) - rows.count
            MXSectionHeader("People", detail: more > 0 ? "\(more) more" : nil)
            ForEach(rows) { item in
                personRow(item, actions: actions)
            }
        }
    }

    private func personRow(_ item: MxrNowPersonItem, actions: ModeActions) -> some View {
        let row = item.row
        let edges = personEdges(row, actions: actions)
        let time = MXDate.compact(row.since)
        return MXSwipeRow(id: row.thread_id, leading: edges.leading, trailing: edges.trailing) {
            Button {
                store.litRowID = row.thread_id
                onNavigate(.person(
                    personKey: "person:\(row.counterparty_email)",
                    accountID: row.account_id,
                    initialTopicID: row.thread_id
                ))
            } label: {
                MXRow(
                    primary: row.displayName,
                    secondary: row.subject,
                    isUnread: row.unread,
                    isLit: store.litRowID == row.thread_id,
                    isNew: item.new_sender != nil,
                    accessibilityLabel: ModeText.joined([
                        row.displayName,
                        row.unread ? "Unread" : nil,
                        row.subject,
                        time,
                        ModeText.reason(item.why)
                    ])
                ) {
                    MXAvatar(name: row.displayName)
                } trail: {
                    if row.starred {
                        MXIcon(.starred, size: .meta)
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
        .contextMenu { MXSwipeActionButtons(leading: edges.leading, trailing: edges.trailing) }
        .mxChangeLanding(store.landedRowIDs.contains(row.message_id) ? AnyHashable(row.message_id) : nil)
    }

    private func personEdges(_ row: MxrDeskRow, actions: ModeActions) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        guard actions.canTriage else { return (nil, nil) }
        let store = self.store
        let screen = self.screen
        let ids = row.message_ids.isEmpty ? [row.message_id] : row.message_ids
        let read = MXSwipeAction(
            id: "read",
            title: row.unread ? "Mark read" : "Mark unread",
            glyph: row.unread ? .read : .unread,
            tone: .neutral,
            removesRow: false
        ) {
            Task { await store.toggleRead(messageIDs: ids, read: row.unread) }
        }
        let star = MXSwipeAction(
            id: "star",
            title: row.starred ? "Remove star" : "Star",
            glyph: row.starred ? .starred : .star,
            tone: .cue,
            removesRow: false
        ) {
            Task { await store.toggleStar(messageIDs: [row.message_id], starred: !row.starred) }
        }
        let done = MXSwipeAction(id: "done", title: "Done here", glyph: .doneHere, tone: .signal) {
            Task { await store.markModeDone(mode: "messages", threadID: row.thread_id, label: row.subject) }
        }
        let snooze = MXSwipeAction(id: "snooze", title: "Snooze", glyph: .snooze, tone: .cue, opensSheet: true) {
            screen.snoozeRow = row
        }
        return (MXSwipeEdge(short: read, long: star), MXSwipeEdge(short: done, long: snooze))
    }

    @ViewBuilder
    private func dueSection(_ now: MxrNowData, actions: ModeActions) -> some View {
        let items = now.due_soon.todos
        if !items.isEmpty {
            let more = Int(now.due_soon.total) - items.count
            MXSectionHeader("Due", detail: more > 0 ? "\(more) more" : nil)
            ForEach(items) { item in
                todoRow(item.todo, actions: actions)
            }
        }
    }

    private func todoRow(_ todo: MxrTodoItem, actions: ModeActions) -> some View {
        let edges = ModeTodoSwipes.edges(for: todo, actions: actions, state: screen)
        return MXSwipeRow(id: todo.id, leading: edges.leading, trailing: edges.trailing) {
            Button {
                store.litRowID = todo.id
                onNavigate(.todo(todoID: todo.id))
            } label: {
                ModeTodoRow(todo: todo, isChecked: screen.tickedIDs.contains(todo.id)) {
                    tick(todo, actions: actions)
                }
                .background(store.litRowID == todo.id ? theme.inkLamp : theme.inkLamp.opacity(0))
            }
            .buttonStyle(.mxRow)
        }
        .contextMenu { MXSwipeActionButtons(leading: edges.leading, trailing: edges.trailing) }
    }

    private func tick(_ todo: MxrTodoItem, actions: ModeActions) {
        guard actions.canTriage, !screen.tickedIDs.contains(todo.id) else { return }
        let store = self.store
        let screen = self.screen
        screen.tickedIDs.insert(todo.id)
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(MXMotion.fast + MXMotion.base))
            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                actions.removeTodoLocally(id: todo.id)
            }
            await store.completeTodo(todo)
            screen.tickedIDs.remove(todo.id)
        }
    }

    @ViewBuilder
    private func updatesSection(_ now: MxrNowData) -> some View {
        let codes = store.freshCodes
        if !codes.isEmpty || now.updates != nil {
            MXSectionHeader("Updates")
            ForEach(codes) { code in
                ModeCodeView(code: code, style: .row)
            }
            if let card = now.updates {
                Button {
                    onNavigate(.updates)
                } label: {
                    MXRow(
                        primary: ModeText.joined([card.line, card.cut_label]) ?? card.title,
                        secondary: card.headline.isEmpty ? nil : card.headline
                    ) {
                        MXIcon(.updates, size: .row)
                            .foregroundStyle(theme.text2)
                    } trail: {
                        MXIcon(.chevronRight, size: .meta)
                            .foregroundStyle(theme.text3)
                            .accessibilityHidden(true)
                    }
                }
                .buttonStyle(.mxRow)
            }
        }
    }

    @ViewBuilder
    private func readingSection(_ now: MxrNowData) -> some View {
        if let pick = now.reading {
            let key = "\(pick.message_id):0"
            MXSectionHeader("Reading")
            Button {
                store.litRowID = key
                onNavigate(.readingItem(itemKey: key, listKeys: [key], index: 0))
            } label: {
                MXRow(
                    primary: pick.sender_name ?? pick.sender_email,
                    secondary: pick.subject,
                    isUnread: true,
                    isLit: store.litRowID == key,
                    secondaryLineLimit: 2
                ) {
                    MXIcon(.reading, size: .row)
                        .foregroundStyle(theme.text2)
                } trail: {
                    MXRowTime(MXDate.compact(pick.date))
                }
            }
            .buttonStyle(.mxRow)
        }
    }

    @ViewBuilder
    private func notNowLine(_ now: MxrNowData) -> some View {
        if let line = now.not_now, !line.isEmpty {
            MXHairline()
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.l)
            Button(action: openNotNow) {
                HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                    Text(line)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .multilineTextAlignment(.leading)
                    Spacer(minLength: MXSpace.s)
                    MXIcon(.chevronRight, size: .meta)
                        .foregroundStyle(theme.text3)
                        .accessibilityHidden(true)
                }
                .padding(.horizontal, MXSpace.pageX)
                .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.mxRow)
        }
    }

    private func openNotNow() {
        if store.fourthTab == .reading {
            store.selectedTab = .reading
        } else {
            onNavigate(.mailbox(lensKind: "reading", title: "Reading"))
        }
    }
}
