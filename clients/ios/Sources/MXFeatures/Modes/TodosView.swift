import SwiftUI

public struct TodosView: View {
    private enum Fold: String {
        case comingUp
        case whenever
        case later
        case done
    }

    private struct Runway {
        let overdue: [MxrTodoItem]
        let today: [MxrTodoItem]
        let comingUp: [MxrTodoItem]
        let whenever: [MxrTodoItem]
        let later: [MxrTodoItem]
        let done: [MxrTodoItem]

        var hasWork: Bool { !overdue.isEmpty || !today.isEmpty }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var screen = ModeScreenState()
    @State private var folded: Set<Fold> = [.later, .done]
    @State private var showsAbout = false
    @State private var showsCatchup = false
    @State private var catchupData: MxrTodoCatchupData?
    @State private var isLoadingCatchup = false

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: () -> Void

    public init(onNavigate: @escaping (AppRoute) -> Void, onManageAccounts: @escaping () -> Void = {}) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
    }

    private var runway: Runway? {
        guard let data = store.todosData else { return nil }
        let byTime: (MxrTodoItem, MxrTodoItem) -> Bool = { ModeTodoDue.sortKey($0) < ModeTodoDue.sortKey($1) }
        return Runway(
            overdue: data.now.filter(\.overdue).sorted(by: byTime),
            today: data.now.filter { !$0.overdue }.sorted(by: byTime),
            comingUp: data.coming_up.flatMap(\.todos).sorted(by: byTime),
            whenever: data.whenever,
            later: data.later.sorted(by: byTime),
            done: data.done_this_week
        )
    }

    private var headerDetail: String? {
        guard let runway else { return nil }
        var parts: [String] = []
        if !runway.overdue.isEmpty { parts.append("\(runway.overdue.count) overdue") }
        if !runway.today.isEmpty { parts.append("\(runway.today.count) today") }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    public var body: some View {
        @Bindable var sheets = screen
        let actions = ModeActions(store: store)
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("To do", detail: headerDetail)
                if let runway {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        sections(runway, actions: actions)
                    }
                    .padding(.bottom, 140)
                    .environment(swipeCoordinator)
                } else {
                    MXSkeletonList(isLoading: true, rowCount: 6) { EmptyView() }
                }
            }
        }
        .mxReturnedRow()
        .background(theme.inkDesk.ignoresSafeArea())
        .refreshable { await store.triggerServerSync() }
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ModeRootToolbar(onManageAccounts: onManageAccounts) {
                Button("Sync now") { Task { await store.triggerServerSync() } }
                Button(folded.contains(.done) ? "Show done" : "Hide done") { toggle(.done) }
                Button("About this page") { showsAbout = true }
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .mxLowTideWork(place: "todo", hasWork: runway?.hasWork ?? false)
        .sheet(item: $sheets.scheduleTodo) { todo in
            SnoozeScheduleSheet { date, label in
                Task { await actions.scheduleTodo(todo, at: date, label: label) }
            }
        }
        .sheet(isPresented: $showsCatchup) {
            catchupSheet(actions: actions)
        }
        .alert("About this page", isPresented: $showsAbout) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(aboutText)
        }
    }

    private var aboutText: String {
        let header = store.todosData?.header.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return header.isEmpty ? "Things email asked you to do, by when to act." : header
    }

    @ViewBuilder
    private func sections(_ runway: Runway, actions: ModeActions) -> some View {
        let catchupCount = Int(store.todosData?.catchup_count ?? 0)
        if catchupCount > 0 {
            Button {
                showsCatchup = true
                Task { await loadCatchup() }
            } label: {
                HStack(spacing: MXSpace.m) {
                    HomeGlyphTile(glyph: .todo)
                    VStack(alignment: .leading, spacing: MXSpace.xxs) {
                        Text("\(MailText.plural(catchupCount, "older task")) to review")
                            .mxFont(.bodyStrong)
                            .foregroundStyle(theme.text1)
                        Text("Decide what to keep or let go from catch-up.")
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                    }
                    Spacer(minLength: MXSpace.s)
                    MXIcon(.chevronRight, size: .meta)
                        .foregroundStyle(theme.signal)
                }
                .padding(.horizontal, MXSpace.l)
                .padding(.vertical, MXSpace.m)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                        .fill(theme.inkLamp)
                )
            }
            .buttonStyle(.mxRow)
            .clipShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.s)
            .accessibilityIdentifier("todos.catchupBanner")
        }
        if !runway.hasWork {
            MXEmptyState(
                title: emptyTitle(for: runway),
                next: emptyNext(for: runway),
                lowTidePlace: "todo"
            )
        }
        if !runway.overdue.isEmpty {
            MXSectionHeader("Overdue", count: runway.overdue.count, tone: .danger)
            ForEach(runway.overdue) { todo in openRow(todo, actions: actions) }
        }
        if !runway.today.isEmpty {
            MXSectionHeader("Today", count: runway.today.count)
            ForEach(runway.today) { todo in openRow(todo, actions: actions) }
        }
        foldable(.comingUp, title: "Coming up", items: runway.comingUp, actions: actions)
        foldable(.whenever, title: "Undated", items: runway.whenever, actions: actions)
        foldable(.later, title: "Later", items: runway.later, actions: actions)
        if !runway.done.isEmpty {
            MXSectionHeader("Done", count: runway.done.count, isFolded: folded.contains(.done)) {
                toggle(.done)
            }
            if !folded.contains(.done) {
                ForEach(runway.done) { todo in doneRow(todo, actions: actions) }
            }
        }
    }

    private func emptyTitle(for runway: Runway) -> String {
        if !runway.comingUp.isEmpty || !runway.whenever.isEmpty || !runway.later.isEmpty {
            return "Nothing due today."
        }
        if let empty = store.todosData?.empty_state, !empty.isEmpty { return empty }
        return "Nothing due today."
    }

    private func emptyNext(for runway: Runway) -> String? {
        if let first = runway.comingUp.first {
            let when = first.when_label.trimmingCharacters(in: .whitespacesAndNewlines)
            if !when.isEmpty {
                return "Next: \(first.title) (\(when))."
            }
            return "Next: \(first.title)."
        }
        if !runway.whenever.isEmpty {
            return "\(MailText.plural(runway.whenever.count, "undated task")) below."
        }
        if !runway.later.isEmpty {
            let count = runway.later.count
            return "\(count) \(count == 1 ? "item" : "items") in Later."
        }
        return nil
    }

    @ViewBuilder
    private func catchupSheet(actions: ModeActions) -> some View {
        NavigationStack {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: MXSpace.m) {
                    if isLoadingCatchup && catchupData == nil {
                        ProgressView().tint(theme.text3)
                            .frame(maxWidth: .infinity, minHeight: 160)
                    } else if let catchup = catchupData, !catchup.todos.isEmpty {
                        if !catchup.why.isEmpty {
                            Text(catchup.why)
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                                .padding(.horizontal, MXSpace.pageX)
                        }
                        ForEach(catchup.todos) { todo in
                            VStack(alignment: .leading, spacing: MXSpace.s) {
                                Text(ModeTodoDue.primary(todo))
                                    .mxFont(.bodyStrong)
                                    .foregroundStyle(theme.text1)
                                if let secondary = ModeTodoDue.secondary(todo) {
                                    Text(secondary)
                                        .mxFont(.meta)
                                        .foregroundStyle(theme.text2)
                                }
                                if actions.canTriage {
                                    HStack(spacing: MXSpace.s) {
                                        MXQuietButton("Keep", glyph: .check, tone: .signal) {
                                            Task { await decideCatchup(decision: "keep", ids: [todo.id], actions: actions) }
                                        }
                                        MXQuietButton("Let go", glyph: .letGo, tone: .secondary) {
                                            Task { await decideCatchup(decision: "let_go", ids: [todo.id], actions: actions) }
                                        }
                                    }
                                }
                            }
                            .padding(MXSpace.m)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(
                                RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                                    .fill(theme.inkLamp)
                            )
                            .padding(.horizontal, MXSpace.pageX)
                        }
                        if actions.canTriage {
                            MXSecondaryButton("Let go of all", glyph: .letGo, fullWidth: true) {
                                Task { await decideCatchup(decision: "let_go_all", ids: [], actions: actions) }
                            }
                            .padding(.horizontal, MXSpace.pageX)
                        }
                    } else {
                        MXEmptyState(title: "Catch-up is clear.")
                    }
                }
                .padding(.vertical, MXSpace.l)
            }
            .background(theme.inkDesk.ignoresSafeArea())
            .mxInlineTitle("Catch up")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { showsCatchup = false }
                        .foregroundStyle(theme.signal)
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func loadCatchup() async {
        guard !store.isSampleMode else { return }
        isLoadingCatchup = true
        defer { isLoadingCatchup = false }
        catchupData = try? await store.api.fetchTodoCatchup(accountID: store.selectedAccountID)
    }

    private func decideCatchup(decision: String, ids: [String], actions: ModeActions) async {
        guard !store.isSampleMode else { return }
        do {
            try await store.api.setTodoCatchup(accountID: store.selectedAccountID, decision: decision, todoIDs: ids)
            await loadCatchup()
            await store.refreshAll()
            if catchupData?.todos.isEmpty ?? true {
                showsCatchup = false
            }
        } catch {
            actions.failed("Could not update catch-up right now.")
        }
    }

    @ViewBuilder
    private func foldable(_ section: Fold, title: String, items: [MxrTodoItem], actions: ModeActions) -> some View {
        if !items.isEmpty {
            MXSectionHeader(title, count: items.count, isFolded: folded.contains(section)) {
                toggle(section)
            }
            if !folded.contains(section) {
                ForEach(items) { todo in openRow(todo, actions: actions) }
            }
        }
    }

    private func toggle(_ section: Fold) {
        withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
            if folded.contains(section) {
                folded.remove(section)
            } else {
                folded.insert(section)
            }
        }
    }

    private func openRow(_ todo: MxrTodoItem, actions: ModeActions) -> some View {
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

    private func doneRow(_ todo: MxrTodoItem, actions: ModeActions) -> some View {
        Button {
            store.litRowID = todo.id
            onNavigate(.todo(todoID: todo.id))
        } label: {
            ModeTodoRow(todo: todo, isChecked: true) {
                guard actions.canTriage else { return }
                Task { await actions.reopenTodo(todo) }
            }
            .background(store.litRowID == todo.id ? theme.inkLamp : theme.inkLamp.opacity(0))
        }
        .buttonStyle(.mxRow)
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
}
