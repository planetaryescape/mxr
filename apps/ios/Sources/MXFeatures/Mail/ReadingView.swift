import SwiftUI

public struct ReadingView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: () -> Void

    @State private var shelf: ReadingShelf = .tonight
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var unsubscribeTarget: MxrReadingItem?
    @State private var isUnsubscribing = false
    @State private var isLoading = false

    enum ReadingShelf: Hashable {
        case tonight
        case later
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

    private var visibleItems: [MxrReadingItem] {
        shelf == .tonight ? tonightItems : laterItems
    }

    private var headerDetail: String {
        "Tonight's edition · \(MailText.plural(tonightItems.count, "issue"))"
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
        .sheet(item: $unsubscribeTarget) { item in
            unsubscribeProof(item)
        }
    }

    @ViewBuilder
    private var emptyState: some View {
        if shelf == .later {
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

    private func unsubscribeProof(_ item: MxrReadingItem) -> some View {
        let sameSource = (tonightItems + laterItems).filter { $0.sender_email.caseInsensitiveCompare(item.sender_email) == .orderedSame }
        let items = sameSource.map { issue in
            MXProofItem(
                id: issue.item_key,
                primary: issue.source,
                secondary: dek(issue),
                trailing: MXDate.compact(issue.arrived_at)
            )
        }
        return MXProofSheet(
            title: "Unsubscribe from \(item.source)",
            explanation: "mxr asks \(item.sender_email) to stop sending. This issue leaves Reading. Earlier issues stay in search.",
            items: items.isEmpty ? [MXProofItem(id: item.item_key, primary: item.source, secondary: dek(item))] : items,
            applyTitle: "Unsubscribe",
            isApplying: isUnsubscribing,
            onApply: { Task { await unsubscribe(item) } },
            onCancel: { unsubscribeTarget = nil }
        )
    }

    private func unsubscribe(_ item: MxrReadingItem) async {
        isUnsubscribing = true
        _ = await store.readingUnsubscribe(item)
        isUnsubscribing = false
        unsubscribeTarget = nil
    }

    private func refresh() async {
        guard !store.isSampleMode else { return }
        isLoading = true
        defer { isLoading = false }
        await store.reloadReading()
    }
}
