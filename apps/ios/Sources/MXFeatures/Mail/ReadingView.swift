import SwiftUI

public struct ReadingView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: () -> Void

    @State private var shelf: ReadingShelf = .tonight
    @State private var timeBudget: ReadingTimeBudget = .any
    @State private var searchText = ""
    @State private var semanticMessageIDs: Set<String> = []
    @State private var semanticThreadIDs: Set<String> = []
    @State private var isSearchingSemantic = false
    @State private var safariItem: MailURLItem?
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var unsubscribeTarget: MxrReadingItem?
    @State private var isLoading = false

    enum ReadingShelf: Hashable {
        case tonight
        case later
    }

    enum ReadingTimeBudget: String, CaseIterable, Identifiable {
        case any
        case quick
        case short
        case medium
        case long

        var id: String { rawValue }

        var title: String {
            switch self {
            case .any: return "Any time"
            case .quick: return "3 min"
            case .short: return "5 min"
            case .medium: return "10 min"
            case .long: return "15+ min"
            }
        }

        func matches(minutes: Int) -> Bool {
            switch self {
            case .any: return true
            case .quick: return minutes <= 3
            case .short: return minutes <= 5
            case .medium: return minutes <= 10
            case .long: return minutes >= 15
            }
        }
    }

    public init(onNavigate: @escaping (AppRoute) -> Void, onManageAccounts: @escaping () -> Void = {}) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
    }

    private var tonightItems: [MxrReadingItem] {
        (store.readingData?.bands.flatMap(\.items) ?? []).filter { !$0.on_later }
    }

    private var laterItems: [MxrReadingItem] {
        store.readingData?.later ?? []
    }

    private var laterCount: Int {
        max(Int(store.readingData?.later_count ?? 0), laterItems.count)
    }

    private var trimmedQuery: String {
        searchText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var isFiltering: Bool {
        timeBudget != .any || !trimmedQuery.isEmpty
    }

    private var baseItems: [MxrReadingItem] {
        if !trimmedQuery.isEmpty {
            var seen = Set<String>()
            return (tonightItems + laterItems).filter { seen.insert($0.item_key).inserted }
        }
        return shelf == .tonight ? tonightItems : laterItems
    }

    private var visibleItems: [MxrReadingItem] {
        baseItems.filter { item in
            guard timeBudget.matches(minutes: remainingMinutes(item)) else { return false }
            guard !trimmedQuery.isEmpty else { return true }
            return matchesLocally(item, query: trimmedQuery)
                || semanticMessageIDs.contains(item.message_id)
                || semanticThreadIDs.contains(item.thread_id)
        }
    }

    private var headerDetail: String {
        if isFiltering {
            return "\(MailText.plural(visibleItems.count, "issue")) matching"
        }
        return "Tonight's edition · \(MailText.plural(tonightItems.count, "issue"))"
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Reading", detail: headerDetail)
                MXSegmentedControl(
                    selection: $shelf,
                    segments: [
                        MXSegment(ReadingShelf.tonight, title: "Tonight"),
                        MXSegment(ReadingShelf.later, title: laterCount > 0 ? "Later · \(laterCount)" : "Later")
                    ]
                )
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.s)

                readingControls
                    .padding(.top, MXSpace.m)
                    .padding(.bottom, MXSpace.m)

                MXSkeletonList(isLoading: store.readingData == nil && isLoading, rowCount: 6, hasLead: true) {
                    if visibleItems.isEmpty {
                        emptyState
                    } else {
                        LazyVStack(spacing: MXSpace.m) {
                            ForEach(visibleItems) { item in
                                row(item)
                            }
                        }
                    }
                }
            }
            .padding(.bottom, 140)
        }
        .environment(swipeCoordinator)
        .mxReturnedRow()
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                AccountMenuButton(onManageAccounts: onManageAccounts)
            }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button {
                        Task { await refresh() }
                    } label: {
                        Label("Refresh", systemImage: MXGlyph.retry.systemName)
                    }
                    Button {
                        store.showSyncSheet = true
                    } label: {
                        Label("Freshness", systemImage: MXGlyph.seen.systemName)
                    }
                } label: {
                    MXIcon(.more, size: .toolbar)
                        .foregroundStyle(theme.text2)
                        .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                }
                .accessibilityLabel("More")
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .mxLowTideWork(place: "reading", hasWork: !tonightItems.isEmpty)
        .refreshable { await refresh() }
        .task {
            if store.readingData == nil { await refresh() }
        }
        .task(id: trimmedQuery) {
            await runSemanticSearch(query: trimmedQuery)
        }
        .sheet(item: $safariItem) { link in
            SafariSheetView(url: link.url)
                .ignoresSafeArea()
        }
        .sheet(item: $unsubscribeTarget) { item in
            let issues = store.readingIssues(from: item)
            let target = store.readingUnsubscribeTarget(item)
            UnsubscribeSenderSheet(target: target, readingIssues: issues) { result in
                Task { await store.finishReadingUnsubscribe(result, name: target.name, issues: issues) }
            }
        }
    }

    private var readingControls: some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            HStack(spacing: MXSpace.s) {
                MXIcon(.search, size: .meta)
                    .foregroundStyle(theme.text3)
                    .accessibilityHidden(true)
                TextField("Search by keyword or topic", text: $searchText)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.search)
                    .accessibilityIdentifier("reading.search")
                if isSearchingSemantic {
                    ProgressView()
                        .controlSize(.small)
                        .tint(theme.text3)
                }
                if !searchText.isEmpty {
                    Button {
                        searchText = ""
                        semanticMessageIDs = []
                        semanticThreadIDs = []
                    } label: {
                        MXIcon(.close, size: .meta)
                            .foregroundStyle(theme.text3)
                            .frame(minWidth: 28, minHeight: 28)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Clear reading search")
                }
            }
            .padding(.horizontal, MXSpace.m)
            .frame(minHeight: MXHit.min)
            .background(
                RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                    .fill(theme.inkLamp)
            )
            .overlay(
                RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                    .strokeBorder(theme.rule, lineWidth: 1)
            )
            .padding(.horizontal, MXSpace.pageX)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: MXSpace.xs) {
                    Text("Time")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .padding(.trailing, MXSpace.xxs)
                    ForEach(ReadingTimeBudget.allCases) { budget in
                        let selected = timeBudget == budget
                        Button {
                            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                                timeBudget = budget
                            }
                        } label: {
                            Text(budget.title)
                                .mxFont(.meta, weight: selected ? 600 : 400, mono: false)
                                .foregroundStyle(selected ? theme.inkDesk : theme.text2)
                                .padding(.horizontal, MXSpace.m)
                                .padding(.vertical, 7)
                                .background(
                                    Capsule(style: .continuous)
                                        .fill(selected ? theme.signal : theme.inkLamp)
                                )
                                .overlay(
                                    Capsule(style: .continuous)
                                        .strokeBorder(selected ? theme.signal : theme.rule, lineWidth: 1)
                                )
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                        .accessibilityIdentifier("reading.time.\(budget.rawValue)")
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
            }
        }
    }

    @ViewBuilder
    private var emptyState: some View {
        if isFiltering {
            MXEmptyState(
                title: "No issues match this filter.",
                next: "Try a different reading time or search term.",
                action: MXEmptyStateAction("Reset filters") {
                    timeBudget = .any
                    searchText = ""
                    semanticMessageIDs = []
                    semanticThreadIDs = []
                }
            )
        } else if shelf == .later {
            MXEmptyState(
                title: "Nothing saved for later.",
                next: tonightItems.isEmpty ? nil : "Next: \(MailText.plural(tonightItems.count, "issue")) in tonight's edition."
            )
        } else if let empty = store.readingData?.empty, empty.never_had_any {
            MXEmptyState(title: "No reading yet.", next: empty.line)
        } else {
            MXEmptyState(
                title: "Tonight's edition is read.",
                next: laterCount > 0 ? "Next: Later has \(laterCount)." : nil,
                lowTidePlace: "reading",
                action: laterCount > 0 ? MXEmptyStateAction("Open Later") { shelf = .later } : nil
            )
        }
    }

    private func row(_ item: MxrReadingItem) -> some View {
        let leading = MXSwipeEdge(short: laterAction(item))
        let trailing = MXSwipeEdge(short: letGoAction(item), long: unsubscribeAction(item))
        return MXSwipeRow(id: item.item_key, leading: leading, trailing: trailing) {
            Button {
                open(item)
            } label: {
                feedCard(item)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(accessibilityText(item))
            .contextMenu {
                MXSwipeActionButtons(leading: leading, trailing: trailing)
                if let urlString = item.marginalia?.read_url, let url = URL(string: urlString) {
                    Button {
                        safariItem = MailURLItem(url: url)
                    } label: {
                        Label("Open in Marginalia", systemImage: MXGlyph.openExternal.systemName)
                    }
                } else {
                    Button {
                        Task { _ = await store.sendReadingToMarginalia(item) }
                    } label: {
                        Label("Send to Marginalia", systemImage: MXGlyph.share.systemName)
                    }
                }
                Button {
                    onNavigate(.sender(email: item.sender_email, accountID: item.account_id, name: sourceName(item)))
                } label: {
                    Label("About this sender", systemImage: MXGlyph.sender.systemName)
                }
            }
        }
    }

    private func sourceName(_ item: MxrReadingItem) -> String {
        item.source.isEmpty ? item.sender_email : item.source
    }

    private func remainingMinutes(_ item: MxrReadingItem) -> Int {
        if item.progress > 0.02 && item.progress < 0.98 {
            return max(Int(((1 - item.progress) * Double(item.minutes)).rounded()), 1)
        }
        return max(Int(item.minutes), 1)
    }

    private func matchesLocally(_ item: MxrReadingItem, query: String) -> Bool {
        let needle = query.lowercased()
        let fields = [
            item.title,
            item.standfirst ?? "",
            item.source,
            item.sender_email,
            item.domain ?? "",
            item.why
        ]
        return fields.contains { $0.lowercased().contains(needle) }
    }

    private func runSemanticSearch(query: String) async {
        guard !store.isSampleMode, query.count >= 2 else {
            semanticMessageIDs = []
            semanticThreadIDs = []
            isSearchingSemantic = false
            return
        }
        isSearchingSemantic = true
        defer { isSearchingSemantic = false }
        try? await Task.sleep(for: .milliseconds(300))
        guard !Task.isCancelled else { return }
        do {
            let page = try await store.api.search(
                query: query,
                mode: "hybrid",
                scope: "messages",
                accountID: store.selectedAccountID,
                limit: 80
            )
            guard !Task.isCancelled else { return }
            let rows = page.groups.flatMap(\.rows)
            semanticMessageIDs = Set(rows.map(\.id))
            semanticThreadIDs = Set(rows.map(\.thread_id))
        } catch {
            guard !Task.isCancelled else { return }
            semanticMessageIDs = []
            semanticThreadIDs = []
        }
    }

    private func feedCard(_ item: MxrReadingItem) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            HStack(spacing: MXSpace.s) {
                MXAvatar(name: sourceName(item), size: 24)
                Text(sourceName(item))
                    .mxFont(.meta, weight: 600, mono: false)
                    .foregroundStyle(theme.text2)
                    .lineLimit(1)
                Spacer(minLength: MXSpace.s)
                Text(MXDate.compact(item.arrived_at))
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
            }
            if !item.title.isEmpty {
                Text(item.title)
                    .mxFont(.title)
                    .foregroundStyle(item.opened ? theme.text2 : theme.text1)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let standfirst = item.standfirst, !standfirst.isEmpty {
                Text(standfirst)
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
                    .multilineTextAlignment(.leading)
                    .lineLimit(3)
            }
            HStack(spacing: MXSpace.s) {
                MXIcon(.reading, size: .meta)
                    .accessibilityHidden(true)
                Text(timeText(item))
                    .mxFont(.meta)
                if let domain = item.domain, !domain.isEmpty {
                    Text("· \(domain)")
                        .mxFont(.meta)
                        .lineLimit(1)
                }
                if item.marginalia != nil {
                    Text("· In Marginalia")
                        .mxFont(.meta)
                        .foregroundStyle(theme.signal)
                        .lineLimit(1)
                }
                Spacer(minLength: 0)
            }
            .foregroundStyle(theme.text3)
            if item.progress > 0.02 && item.progress < 0.98 {
                ProgressView(value: item.progress)
                    .tint(theme.signal)
            }
        }
        .padding(MXSpace.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                .fill(store.litRowID == item.item_key ? theme.selection : theme.inkLamp)
        )
        .contentShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
        .padding(.horizontal, MXSpace.pageX)
    }

    private func dek(_ item: MxrReadingItem) -> String {
        if !item.title.isEmpty { return item.title }
        return item.standfirst ?? ""
    }

    private func timeText(_ item: MxrReadingItem) -> String {
        if item.progress > 0.02 && item.progress < 0.98 {
            let left = max(Int(((1 - item.progress) * Double(item.minutes)).rounded()), 1)
            return "\(left) min left"
        }
        return "\(max(item.minutes, 1)) min"
    }

    private func accessibilityText(_ item: MxrReadingItem) -> String {
        var parts = [item.source, item.opened ? "Opened" : "New", dek(item), timeText(item)]
        if !item.why.isEmpty { parts.append(item.why) }
        return parts.joined(separator: ". ")
    }

    private func open(_ item: MxrReadingItem) {
        let keys = visibleItems.map(\.item_key)
        let index = keys.firstIndex(of: item.item_key) ?? 0
        store.litRowID = item.item_key
        onNavigate(.readingItem(itemKey: item.item_key, listKeys: keys, index: index))
    }

    private func laterAction(_ item: MxrReadingItem) -> MXSwipeAction {
        let toLater = !item.on_later
        return MXSwipeAction(
            id: toLater ? "later" : "tonight",
            title: toLater ? "Later" : "Tonight",
            glyph: .snooze,
            tone: .cue
        ) {
            setLater(item, toLater: toLater)
        }
    }

    private func letGoAction(_ item: MxrReadingItem) -> MXSwipeAction {
        MXSwipeAction(id: "letgo", title: "Let go", glyph: .letGo, tone: .signal) {
            letGo(item)
        }
    }

    private func unsubscribeAction(_ item: MxrReadingItem) -> MXSwipeAction {
        MXSwipeAction(id: "unsubscribe", title: "Unsubscribe", glyph: .unsubscribe, tone: .danger, opensSheet: true) {
            unsubscribeTarget = item
        }
    }

    private func setLater(_ item: MxrReadingItem, toLater: Bool) {
        Task { await store.readingLater(item, toLater: toLater) }
    }

    private func letGo(_ item: MxrReadingItem) {
        Task { await store.readingLetGo(item) }
    }

    private func refresh() async {
        guard !store.isSampleMode else { return }
        isLoading = true
        defer { isLoading = false }
        await store.reloadReading()
    }
}
