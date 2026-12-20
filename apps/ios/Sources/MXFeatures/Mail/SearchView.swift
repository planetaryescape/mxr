import SwiftUI

public struct SearchView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let onNavigate: (AppRoute) -> Void

    @AppStorage("mxr.search.mode") private var modeRaw: String = SearchMode.hybrid.rawValue

    @FocusState private var focused: Bool
    @State private var hasPresented = false
    @State private var query = ""
    @State private var submittedQuery: String?
    @State private var results: [MailThreadRowModel] = []
    @State private var totalCount = 0
    @State private var ranOnPhone = false
    @State private var serverFailure: String?
    @State private var isSearching = false
    @State private var generation = 0
    @State private var searchTask: Task<Void, Never>?
    @State private var semanticStatus: MxrAPIClient.MxrSemanticStatus?
    @State private var didRequestSemanticStatus = false
    @State private var showsSaveSearch = false
    @State private var saveName = ""
    @State private var isSavingSearch = false
    @State private var snoozeTarget: MailThreadRowModel?
    @State private var swipeCoordinator = MXSwipeCoordinator()

    public init(onNavigate: @escaping (AppRoute) -> Void) {
        self.onNavigate = onNavigate
    }

    private var mode: SearchMode { SearchMode(rawValue: modeRaw) ?? .hybrid }

    private var modeBinding: Binding<SearchMode> {
        Binding(
            get: { SearchMode(rawValue: modeRaw) ?? .hybrid },
            set: { modeRaw = $0.rawValue }
        )
    }

    private var searchesOnPhone: Bool { store.isSampleMode || store.isOffline }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                header
                if !searchesOnPhone {
                    MXSegmentedControl(
                        selection: modeBinding,
                        segments: SearchMode.allCases.map { MXSegment($0, title: $0.title) }
                    )
                    .accessibilityLabel("Search mode")
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.s)
                } else if !store.isSampleMode {
                    Text("Exact search on this phone")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.vertical, MXSpace.s)
                }
                if let indexNotice {
                    Text(indexNotice)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.top, MXSpace.s)
                        .accessibilityAddTraits(.updatesFrequently)
                }
                if let submittedQuery {
                    resultsSection(for: submittedQuery)
                } else {
                    startSection
                }
            }
            .padding(.bottom, 120)
        }
        .environment(swipeCoordinator)
        .scrollDismissesKeyboard(.immediately)
        .mxReturnedRow()
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .searchable(text: $query, prompt: "Search mail")
        .searchPresentationToolbarBehavior(.avoidHidingContent)
        .searchFocused($focused)
        .onAppear {
            guard !hasPresented else { return }
            hasPresented = true
            focused = store.pendingSearchQuery == nil && submittedQuery == nil
        }
        .onSubmit(of: .search) { run(query) }
        .task(id: store.pendingSearchQuery) {
            guard let pending = store.pendingSearchQuery else { return }
            store.pendingSearchQuery = nil
            query = pending
            run(pending)
        }
        .onChange(of: query) { _, newValue in
            if newValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                clearResults()
            }
        }
        .onChange(of: modeRaw) { _, _ in
            if let submittedQuery { run(submittedQuery) }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .task { await refreshSavedSearches() }
        .task(id: modeRaw) { await loadSemanticStatus() }
        .alert("Save this search", isPresented: $showsSaveSearch) {
            TextField("Name", text: $saveName)
                .textInputAutocapitalization(.sentences)
            Button("Save") {
                Task { await saveCurrentSearch() }
            }
            .disabled(saveName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("It shows under Saved when the search box is empty.")
        }
        .sheet(item: $snoozeTarget) { target in
            SnoozeScheduleSheet(title: "When should this come back?", actionLabel: "Snooze") { date, label in
                snooze(target, until: date, label: label)
            }
        }
        .onDisappear { searchTask?.cancel() }
    }

    private var savedSearch: MxrSavedSearch? {
        guard let submittedQuery else { return nil }
        return store.savedSearches.first { $0.query.trimmingCharacters(in: .whitespacesAndNewlines) == submittedQuery }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: MXSpace.xxs) {
            Text(savedSearch?.name ?? "Search")
                .mxFont(.largeTitle)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            if let submittedQuery, savedSearch == nil {
                HStack(spacing: MXSpace.s) {
                    Text("Results for \"\(submittedQuery)\"")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Spacer(minLength: MXSpace.s)
                    if canSaveSearch {
                        Button(isSavingSearch ? "Saving..." : "Save search") {
                            saveName = submittedQuery
                            showsSaveSearch = true
                        }
                        .buttonStyle(MXQuietButtonStyle(tone: .signal))
                        .disabled(isSavingSearch)
                        .padding(.trailing, -MXSpace.s)
                        .accessibilityHint("Name this search and keep it under Saved")
                    }
                }
                .frame(minHeight: MXHit.min, alignment: .leading)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.xs)
        .padding(.bottom, MXSpace.s)
    }

    private func askRow(question: String?) -> some View {
        Button {
            onNavigate(.ask(initialQuestion: question))
        } label: {
            HStack(spacing: MXSpace.m) {
                MXIcon(.ask, size: .row)
                    .foregroundStyle(theme.signal)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(question.map { "Ask: \($0)" } ?? "Ask about your mail")
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                    Text(question == nil ? "Get an answer with the emails it comes from" : "Get an answer instead of a list")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .lineLimit(1)
                }
                Spacer(minLength: MXSpace.s)
                MXIcon(.chevronRight, size: .meta)
                    .foregroundStyle(theme.text3)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, MXSpace.rowX)
            .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .accessibilityIdentifier("search.ask")
    }

    @ViewBuilder
    private var startSection: some View {
        let saved = store.savedSearches
        let recent = store.recentSearches
        askRow(question: nil)
            .padding(.top, MXSpace.s)
        MXHairline()
        if saved.isEmpty && recent.isEmpty {
            MXEmptyState(
                title: "Search all your mail.",
                next: searchesOnPhone
                    ? "Try a sender, a subject or a few words from a message."
                    : "Exact matches words. Meaning finds mail about the same thing."
            )
        } else {
            if !saved.isEmpty {
                MXSectionHeader("Saved")
                ForEach(saved) { search in
                    savedRow(search)
                }
            }
            if !recent.isEmpty {
                MXSectionHeader("Recent")
                ForEach(recent, id: \.self) { text in
                    recentRow(text)
                }
            }
        }
    }

    private func savedRow(_ search: MxrSavedSearch) -> some View {
        Button {
            query = search.query
            run(search.query)
        } label: {
            HStack(spacing: MXSpace.m) {
                MXIcon(.search, size: .meta)
                    .foregroundStyle(theme.text3)
                    .accessibilityHidden(true)
                Text(search.name)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .lineLimit(1)
                Spacer(minLength: MXSpace.s)
                if let unread = search.unread_count, unread > 0 {
                    Text("\(unread)")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                }
            }
            .padding(.horizontal, MXSpace.rowX)
            .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .accessibilityLabel(search.name)
        .accessibilityHint("Runs this saved search")
    }

    private func recentRow(_ text: String) -> some View {
        HStack(spacing: 0) {
            Button {
                query = text
                run(text)
            } label: {
                HStack(spacing: MXSpace.m) {
                    MXIcon(.search, size: .meta)
                        .foregroundStyle(theme.text3)
                        .accessibilityHidden(true)
                    Text(text)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                    Spacer(minLength: MXSpace.s)
                }
                .padding(.leading, MXSpace.rowX)
                .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.mxRow)
            .accessibilityLabel(text)
            .accessibilityHint("Searches again")
            Button {
                withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                    store.removeRecentSearch(text)
                }
            } label: {
                MXIcon(.close, size: .meta)
                    .foregroundStyle(theme.text3)
                    .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .padding(.trailing, MXSpace.xs)
            .accessibilityLabel("Remove \(text) from recent searches")
        }
    }

    @ViewBuilder
    private func resultsSection(for text: String) -> some View {
        if savedSearch == nil {
            askRow(question: text)
                .padding(.top, MXSpace.s)
            MXHairline()
        }
        if let notice = phoneNotice {
            Text(notice)
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.m)
                .accessibilityAddTraits(.updatesFrequently)
        }
        if isSearching && results.isEmpty {
            MXSkeletonList(isLoading: true, rowCount: 6, hasLead: true) {
                EmptyView()
            }
            .padding(.top, MXSpace.m)
        } else if results.isEmpty {
            MXEmptyState(
                title: "No mail matches \"\(text)\".",
                next: emptyNext
            )
        } else {
            MXSectionHeader(MailText.plural(totalCount, "conversation"))
            let ids = results.compactMap(\.threadID)
            ForEach(Array(results.enumerated()), id: \.element.id) { offset, model in
                MailThreadRowView(
                    model: model,
                    isLit: store.litRowID == model.id,
                    isEditing: false,
                    isSelected: false,
                    leading: swipeEdges(model).leading,
                    trailing: swipeEdges(model).trailing,
                    onTap: { open(model, at: offset, in: ids) }
                )
                MXHairline()
                    .padding(.leading, MXSpace.rowX + MXSpace.leadW + MXSpace.leadGap)
            }
        }
    }

    private var phoneNotice: String? {
        guard ranOnPhone, !store.isSampleMode else { return nil }
        var lines: [String] = []
        if let serverFailure {
            lines.append("The server did not answer, so this searched what's on this phone. \(serverFailure)")
        } else {
            lines.append("Searching what's on this phone.")
        }
        if mode != .exact {
            lines.append("\(mode.title) needs the server. These are exact matches.")
        }
        return lines.joined(separator: " ")
    }

    private var indexNotice: String? {
        guard !searchesOnPhone, mode != .exact, let status = semanticStatus else { return nil }
        guard !status.ready, status.total_messages > 0 else { return nil }
        let indexed = min(status.indexed_messages, status.total_messages)
        let ready = indexed.formatted()
        let total = status.total_messages.formatted()
        return "Meaning index: \(ready) of \(total) messages ready. \(mode.title) results may miss mail until it finishes."
    }

    private var canSaveSearch: Bool {
        store.isSampleMode || (!store.isOffline && store.credentials != nil)
    }

    private func saveCurrentSearch() async {
        guard let text = submittedQuery, !isSavingSearch else { return }
        let name = saveName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        isSavingSearch = true
        defer { isSavingSearch = false }
        if await store.saveSearch(name: name, query: text, mode: mode.apiValue) {
            saveName = ""
        } else {
            MXHaptics.shared.failure()
        }
    }

    private func loadSemanticStatus() async {
        guard mode != .exact, !didRequestSemanticStatus, !searchesOnPhone else { return }
        didRequestSemanticStatus = true
        do {
            semanticStatus = try await store.api.fetchSemanticStatus()
        } catch is CancellationError {
            didRequestSemanticStatus = false
        } catch {
            semanticStatus = nil
        }
    }

    private var emptyNext: String {
        if store.isSampleMode { return "Try a name or subject from the sample inbox." }
        if ranOnPhone {
            return "Only mail stored on this phone was searched. Try fewer words."
        }
        return mode == .meaning ? "Try Exact, or fewer words." : "Try Meaning, or fewer words."
    }

    private func swipeEdges(_ model: MailThreadRowModel) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        guard !store.isSampleMode, store.hasCapability("mail_triage"), let threadID = model.threadID, !model.messageIDs.isEmpty else { return (nil, nil) }
        let markRead = model.unread
        let read = MXSwipeAction(
            id: "read",
            title: markRead ? "Mark read" : "Mark unread",
            glyph: markRead ? .read : .unread,
            tone: markRead ? .signal : .neutral,
            removesRow: false
        ) {
            Task {
                if await store.toggleRead(messageIDs: model.messageIDs, read: markRead, threadID: threadID),
                   let current = results.first(where: { $0.id == model.id }) {
                    replace(current, with: current.with(unread: !markRead))
                }
            }
        }
        let star = MXSwipeAction(
            id: "star",
            title: model.starred ? "Remove star" : "Star",
            glyph: model.starred ? .star : .starred,
            tone: .cue,
            removesRow: false
        ) {
            Task {
                if await store.toggleStar(threadID: threadID, messageIDs: model.starTargets, starred: !model.starred),
                   let current = results.first(where: { $0.id == model.id }) {
                    replace(current, with: current.with(starred: !model.starred))
                }
            }
        }
        let done = MXSwipeAction(id: "done", title: "Done here", glyph: .doneHere, tone: .signal) {
            drop(model)
            Task { await store.archiveMessages(model.messageIDs, threadID: threadID, label: model.secondary ?? model.primary) }
        }
        let snooze = MXSwipeAction(id: "snooze", title: "Snooze", glyph: .snooze, tone: .cue, opensSheet: true) {
            snoozeTarget = model
        }
        return store.mailSwipes.edges([.read: read, .star: star, .done: done, .snooze: snooze])
    }

    private func replace(_ model: MailThreadRowModel, with updated: MailThreadRowModel) {
        guard let index = results.firstIndex(where: { $0.id == model.id }) else { return }
        results[index] = updated
    }

    private func drop(_ model: MailThreadRowModel) {
        guard results.contains(where: { $0.id == model.id }) else { return }
        results.removeAll { $0.id == model.id }
        totalCount = max(0, totalCount - 1)
    }

    private func snooze(_ model: MailThreadRowModel, until date: Date, label: String) {
        guard let threadID = model.threadID, let messageID = model.latestMessageID else { return }
        drop(model)
        Task { await store.snooze(messageID: messageID, threadID: threadID, until: MailText.iso(date), label: label) }
    }

    private func open(_ model: MailThreadRowModel, at offset: Int, in ids: [String]) {
        guard let threadID = model.threadID else { return }
        store.litRowID = model.id
        let index = ids.firstIndex(of: threadID) ?? offset
        onNavigate(.thread(threadID: threadID, listThreadIDs: ids, index: index))
    }

    private func clearResults() {
        searchTask?.cancel()
        searchTask = nil
        generation += 1
        submittedQuery = nil
        results = []
        totalCount = 0
        ranOnPhone = false
        serverFailure = nil
        isSearching = false
    }

    private func run(_ raw: String) {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else {
            clearResults()
            return
        }
        focused = false
        searchTask?.cancel()
        generation += 1
        let ticket = generation
        if submittedQuery != text {
            results = []
            totalCount = 0
        }
        submittedQuery = text
        isSearching = true
        let selectedMode = mode
        searchTask = Task {
            await perform(text, mode: selectedMode, ticket: ticket)
        }
    }

    private func perform(_ text: String, mode selectedMode: SearchMode, ticket: Int) async {
        store.addRecentSearch(text)
        if searchesOnPhone {
            let rows = await searchPhone(text)
            guard ticket == generation, !Task.isCancelled else { return }
            show(rows, total: rows.count, onPhone: true, failure: nil)
            return
        }
        do {
            let page = try await store.api.search(
                query: text,
                mode: selectedMode.apiValue,
                accountID: store.selectedAccountID
            )
            guard ticket == generation, !Task.isCancelled else { return }
            let models = Self.models(from: page.groups.flatMap(\.rows))
            let total = max(Int(page.total), models.count)
            show(models, total: total, onPhone: false, failure: nil)
        } catch is CancellationError {
            return
        } catch {
            guard ticket == generation, !Task.isCancelled else { return }
            let rows = await searchPhone(text)
            guard ticket == generation, !Task.isCancelled else { return }
            show(rows, total: rows.count, onPhone: true, failure: error.localizedDescription)
        }
    }

    private func show(_ models: [MailThreadRowModel], total: Int, onPhone: Bool, failure: String?) {
        results = models
        totalCount = total
        ranOnPhone = onPhone
        serverFailure = failure
        isSearching = false
    }

    private func searchPhone(_ text: String) async -> [MailThreadRowModel] {
        if store.isSampleMode {
            let page = SampleMailboxProvider.mailbox(
                lensKind: "saved_search", labelID: nil, savedQuery: text, accountID: store.selectedAccountID
            )
            return Self.models(from: page.mailbox.groups.flatMap(\.rows))
        }
        guard let namespace = store.credentials?.cacheNamespace else { return [] }
        guard let accountID = store.selectedAccountID else {
            let rows = await store.cache.searchOffline(query: text, namespace: namespace)
            return Self.models(from: rows)
        }
        let rows = await store.cache.searchOffline(query: text, namespace: namespace, limit: 500)
            .filter { $0.accountID == accountID }
            .prefix(50)
        return Self.models(from: Array(rows))
    }

    private func refreshSavedSearches() async {
        guard !store.isSampleMode, !store.isOffline, store.credentials != nil else { return }
        if let fresh = try? await store.api.fetchSavedSearches() {
            store.savedSearches = fresh
        }
    }

    private static func models(from rows: [MxrMessageRow]) -> [MailThreadRowModel] {
        var seen = Set<String>()
        return rows
            .filter { seen.insert($0.thread_id).inserted }
            .map { row in
                MailThreadRowModel(
                    row: row,
                    lensKind: "search",
                    showSnippet: true,
                    readOverride: nil,
                    starOverride: nil
                )
            }
    }

    private static func models(from rows: [CachedSearchRow]) -> [MailThreadRowModel] {
        var seen = Set<String>()
        return rows
            .filter { seen.insert($0.threadID).inserted }
            .map { row in
                let sender = row.sender.trimmingCharacters(in: .whitespacesAndNewlines)
                let subject = row.subject.trimmingCharacters(in: .whitespacesAndNewlines)
                let snippet = row.snippet.trimmingCharacters(in: .whitespacesAndNewlines)
                let subjectText = subject.isEmpty ? "No subject" : subject
                return MailThreadRowModel(
                    id: row.threadID,
                    threadID: row.threadID,
                    accountID: row.accountID,
                    primary: sender.isEmpty ? "Unknown sender" : sender,
                    secondary: snippet.isEmpty ? subjectText : "\(subjectText) · \(snippet)",
                    date: row.date,
                    unread: row.unread,
                    avatarName: sender.isEmpty ? "?" : sender
                )
            }
    }
}

private enum SearchMode: String, CaseIterable, Hashable {
    case exact
    case hybrid
    case meaning

    var title: String {
        switch self {
        case .exact: "Exact"
        case .hybrid: "Hybrid"
        case .meaning: "Meaning"
        }
    }

    var apiValue: String {
        switch self {
        case .exact: "lexical"
        case .hybrid: "hybrid"
        case .meaning: "semantic"
        }
    }
}
