import SwiftUI

public struct InboxHomeView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var screen = ModeScreenState()
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var showsAbout = false
    @State private var showsCompactTitle = false

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: () -> Void

    private static let recentLimit = 6

    public init(onNavigate: @escaping (AppRoute) -> Void, onManageAccounts: @escaping () -> Void = {}) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
    }

    private func visible(_ rows: [MxrMessagesRow]) -> [MxrMessagesRow] {
        rows.filter { !screen.hiddenIDs.contains($0.id) }
    }

    private var breakthroughs: [MxrNowBreakthrough] {
        (store.nowData?.breakthroughs ?? []).filter { !screen.hiddenIDs.contains($0.id) }
    }

    private var unaccountedUnreadCount: Int {
        if let unaccounted = store.nowData?.unaccounted {
            return Int(unaccounted.unread_count)
        }
        return Int(store.mailboxCache["inbox"]?.mailbox.counts.unread ?? 0)
    }

    public var body: some View {
        @Bindable var sheets = screen
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Inbox")
                ModeCodeBanners(codes: store.codes)
                breakthroughSection
                screenerBanner
                needsSortingBanner
                if let data = store.messagesData {
                    yourTurn(data)
                    bundles
                    inboxSafetyNet
                    pinnedAndRecent(data)
                } else if store.messagesLoadFailed {
                    MXErrorState(
                        title: "Could not load the people who wrote to you.",
                        stillWorks: "Your boxes and search still work.",
                        fixTitle: "Try again",
                        onFix: { Task { await store.refreshAll() } }
                    )
                    bundles
                    inboxSafetyNet
                } else {
                    bundles
                    inboxSafetyNet
                    MXSkeletonList(isLoading: true, rowCount: 8, hasLead: true) { EmptyView() }
                }
            }
            .padding(.bottom, MXSpace.xxl)
            .environment(swipeCoordinator)
        }
        .mxReturnedRow()
        .background(theme.inkDesk.ignoresSafeArea())
        .refreshable { await store.triggerServerSync() }
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .onScrollGeometryChange(for: Bool.self) { geometry in
            geometry.contentOffset.y + geometry.contentInsets.top > MXHit.min
        } action: { _, hidden in
            showsCompactTitle = hidden
        }
        .toolbar {
            if store.isSampleMode || showsCompactTitle {
                ToolbarItem(placement: .principal) {
                    HStack(spacing: MXSpace.s) {
                        if store.isSampleMode {
                            MXMailMark(size: MXSize.accountMarkHeight)
                            Text("Sample mail")
                                .mxFont(.meta, weight: 600)
                                .foregroundStyle(theme.text2)
                                .accessibilityLabel("Sample mail. Nothing here is real.")
                        } else {
                            Text("Inbox")
                                .mxFont(.heading)
                                .foregroundStyle(theme.text1)
                        }
                    }
                    .lineLimit(1)
                    .dynamicTypeSize(...DynamicTypeSize.xLarge)
                }
            }
            ModeRootToolbar(onManageAccounts: onManageAccounts) {
                Button("Sync now") { Task { await store.triggerServerSync() } }
                if !store.newSenders.isEmpty {
                    Button("Screen new senders") { onNavigate(.screener) }
                }
                if store.needsSortingCount > 0 {
                    Button("Needs sorting") { onNavigate(.arrivals(initialTab: "sorting")) }
                }
                Button("Arrivals") { onNavigate(.arrivals(initialTab: "since")) }
                Button("Inbox and Boxes") { onNavigate(.inboxLayout) }
                Button("Sync status") { store.showSyncSheet = true }
                Button("About this page") { showsAbout = true }
            }
        }
        .mxOfflineBanner(store.isSampleMode ? nil : store.offlineBannerMessage)
        .mxLowTideWork(
            place: "messages",
            hasWork: !(store.messagesData?.your_turn.isEmpty ?? true) || !breakthroughs.isEmpty
        )
        .onChange(of: store.messagesData?.generated_at) { _, _ in
            screen.hiddenIDs.removeAll()
        }
        .sheet(item: $sheets.moveTarget) { target in
            MoveToModeSheet(
                messageID: target.messageID,
                senderLabel: target.senderLabel,
                subjectLabel: target.subjectLabel,
                initialSenderRule: target.senderRule
            )
        }
        .alert("About Inbox", isPresented: $showsAbout) {
            Button("OK", role: .cancel) {}
        } message: {
            Text("Important mail from any mode breaks through at the top, followed by people waiting on you. Updates, Reading, Archive, and To do wait in their bundles, and everything else in Inbox stays accounted for below.")
        }
    }

    @ViewBuilder
    private var breakthroughSection: some View {
        let items = breakthroughs
        if !items.isEmpty {
            let total = max(items.count, Int(store.nowData?.breakthrough_total ?? 0))
            HomeSectionTitle("Needs attention", count: total)
            HomeCard {
                ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                    breakthroughRow(item, allIDs: items.map(\.thread_id), showsDivider: index < items.count - 1)
                }
            }
        }
    }

    private func breakthroughRow(_ item: MxrNowBreakthrough, allIDs: [String], showsDivider: Bool) -> some View {
        let sender = item.sender_name ?? item.sender_email
        let levelText = item.level == "urgent" ? "Urgent" : "Important"
        let levelTone: Color = item.level == "urgent" ? theme.danger : theme.cue
        let modeGlyph = ModeText.modeGlyph(item.home)
        return Button {
            store.litRowID = item.id
            onNavigate(.thread(
                threadID: item.thread_id,
                listThreadIDs: allIDs,
                index: allIDs.firstIndex(of: item.thread_id) ?? 0
            ))
        } label: {
            HStack(alignment: .top, spacing: MXSpace.m) {
                HomeGlyphTile(glyph: modeGlyph)
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    HStack(spacing: MXSpace.xs) {
                        Text(sender)
                            .mxFont(.bodyStrong)
                            .foregroundStyle(theme.text1)
                            .lineLimit(1)
                        Text(levelText)
                            .mxFont(.eyebrow)
                            .foregroundStyle(levelTone)
                        Spacer(minLength: 0)
                        MXRowTime(MXDate.compact(item.date))
                    }
                    Text(item.subject.isEmpty ? "(no subject)" : item.subject)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                    if !item.why.isEmpty {
                        Text(item.why)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .lineLimit(2)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, MXSpace.l)
            .padding(.vertical, MXSpace.m)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .contextMenu {
            Button {
                screen.hiddenIDs.insert(item.id)
                Task { await store.dismissBreakthrough(item) }
            } label: {
                Label("Dismiss alert", systemImage: MXGlyph.check.systemName)
            }
        }
        .overlay(alignment: .bottom) {
            if showsDivider {
                MXHairline()
                    .padding(.leading, MXSpace.l + MXSize.modeTile + MXSpace.m)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(ModeText.joined([levelText, sender, item.subject, item.why]) ?? sender)
        .accessibilityIdentifier("inbox.breakthrough.\(item.id)")
    }

    @ViewBuilder
    private var screenerBanner: some View {
        let senders = store.newSenders
        if !senders.isEmpty {
            Button {
                onNavigate(.screener)
            } label: {
                HStack(spacing: MXSpace.m) {
                    HStack(spacing: -10) {
                        ForEach(senders.prefix(typeSize.isAccessibilitySize ? 1 : 3)) { item in
                            MXAvatar(name: item.display_name ?? item.sender_email, size: MXSize.modeTile)
                                .overlay(Circle().strokeBorder(theme.inkLamp, lineWidth: 2))
                        }
                    }
                    VStack(alignment: .leading, spacing: MXSpace.xxs) {
                        Text(senders.count == 1 ? "New sender" : "\(senders.count) new senders")
                            .mxFont(.bodyStrong)
                            .foregroundStyle(theme.text1)
                        Text(senders.prefix(2).map { $0.display_name ?? $0.sender_email }.joined(separator: ", "))
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .lineLimit(1)
                    }
                    Spacer(minLength: MXSpace.s)
                    HStack(spacing: MXSpace.xs) {
                        if !typeSize.isAccessibilitySize && senders.count == 1 && store.hasCapability("mail_triage") {
                            Text("Screen").mxFont(.control, weight: 600)
                        }
                        MXIcon(.chevronRight, size: .meta)
                    }
                    .foregroundStyle(theme.signal)
                }
                .padding(.horizontal, MXSpace.l)
                .padding(.vertical, MXSpace.m)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                        .fill(theme.inkLamp)
                )
                .contentShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
            }
            .buttonStyle(.mxRow)
            .clipShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.s)
            .accessibilityElement(children: .combine)
            .accessibilityLabel(MailText.plural(senders.count, "new sender"))
            .accessibilityHint("Review mail from new senders")
            .accessibilityIdentifier("inbox.screener")
        }
    }

    @ViewBuilder
    private var needsSortingBanner: some View {
        let count = store.needsSortingCount
        if count > 0 {
            Button {
                onNavigate(.arrivals(initialTab: "sorting"))
            } label: {
                HStack(spacing: MXSpace.m) {
                    HomeGlyphTile(glyph: .arrivals)
                    VStack(alignment: .leading, spacing: MXSpace.xxs) {
                        Text(count == 1 ? "1 email needs sorting" : "\(count) emails need sorting")
                            .mxFont(.bodyStrong)
                            .foregroundStyle(theme.text1)
                        if let first = store.needsSortingItems.first {
                            Text(first.line.isEmpty ? first.subject : first.line)
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                                .lineLimit(1)
                        }
                    }
                    Spacer(minLength: MXSpace.s)
                    MXIcon(.chevronRight, size: .meta)
                        .foregroundStyle(theme.cue)
                }
                .padding(.horizontal, MXSpace.l)
                .padding(.vertical, MXSpace.m)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                        .fill(theme.inkLamp)
                )
                .contentShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
            }
            .buttonStyle(.mxRow)
            .clipShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.s)
            .accessibilityElement(children: .combine)
            .accessibilityLabel("\(count) need sorting")
            .accessibilityIdentifier("inbox.needsSorting")
        }
    }

    @ViewBuilder
    private func yourTurn(_ data: MxrMessagesData) -> some View {
        let rows = visible(data.your_turn)
        if rows.isEmpty {
            if breakthroughs.isEmpty {
                let nextLine: String = {
                    if unaccountedUnreadCount > 0 {
                        return "\(MailText.plural(unaccountedUnreadCount, "other unread email")) waiting in Inbox below."
                    }
                    return "No one is waiting on a reply from you."
                }()
                MXEmptyState(
                    title: unaccountedUnreadCount > 0 ? "No replies waiting." : "You're all caught up.",
                    next: nextLine,
                    lowTidePlace: "messages",
                    lowTideSize: .small
                )
            }
        } else {
            HomeSectionTitle("Your turn", count: rows.count)
            ForEach(rows) { row in
                MessagesPersonRow(row: row, screen: screen, onNavigate: onNavigate)
            }
        }
    }

    private var bundleItems: [(glyph: MXGlyph, title: String, summary: String?, count: Int, route: AppRoute)] {
        var items: [(glyph: MXGlyph, title: String, summary: String?, count: Int, route: AppRoute)] = []
        if let updates = store.updatesData {
            let lines = updates.needs_a_look + updates.changed + updates.routine
            let names = Array(NSOrderedSet(array: lines.map(\.source_name)).compactMap { $0 as? String }.prefix(3))
            var parts: [String] = []
            if !names.isEmpty { parts.append(names.joined(separator: ", ")) }
            if updates.since.message_count > 0 {
                parts.append("\(updates.since.message_count) arriving for \(updates.cut.next_label)")
            }
            let badge = store.updatesUnseenCount + Int(updates.since.message_count)
            items.append((.updates, "Updates", parts.isEmpty ? nil : parts.joined(separator: " · "), badge, .updates))
        }
        if store.readingData != nil {
            let tonight = store.tonightReading
            let sources = Array(NSOrderedSet(array: tonight.map(\.source)).compactMap { $0 as? String }.prefix(3))
            items.append((.reading, "Reading", sources.isEmpty ? "Nothing new to read" : sources.joined(separator: ", "), tonight.count, .reading))
        }
        if let records = store.recordsData {
            let latest = records.records.first.map { ModeText.joined([$0.issuer, $0.title]) ?? $0.kind_label }
            items.append((.archive, "Archive", latest, records.coming_up.count, .archive))
        }
        if let todos = store.todosData {
            let comingUpCount = todos.coming_up.reduce(0) { $0 + $1.todos.count }
            let wheneverCount = todos.whenever.count
            let catchupCount = Int(todos.catchup_count)
            let summary: String? = {
                if let first = todos.now.first?.title { return first }
                var extra: [String] = []
                if catchupCount > 0 { extra.append("\(catchupCount) to review") }
                if wheneverCount > 0 { extra.append("\(wheneverCount) undated") }
                if comingUpCount > 0 { extra.append("\(comingUpCount) coming up") }
                if !extra.isEmpty { return extra.joined(separator: " · ") }
                return todos.headline.isEmpty ? nil : todos.headline
            }()
            let badge = todos.now.count + catchupCount
            items.append((.todo, "To do", summary, badge, .todos))
        }
        return items
    }

    @ViewBuilder
    private var bundles: some View {
        let items = bundleItems
        if !items.isEmpty {
            HomeSectionTitle("Bundles")
            HomeCard {
                ForEach(Array(items.enumerated()), id: \.element.title) { index, item in
                    HomeBundleRow(
                        glyph: item.glyph,
                        title: item.title,
                        summary: item.summary,
                        count: item.count,
                        showsDivider: index < items.count - 1
                    ) {
                        onNavigate(item.route)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var inboxSafetyNet: some View {
        let unaccounted = store.nowData?.unaccounted
        let unreadOther = unaccountedUnreadCount
        let arrivals = store.arrivalsData
        let sendersSummary: String = {
            if let senders = unaccounted?.sample_senders, !senders.isEmpty {
                return senders.joined(separator: ", ")
            }
            return unreadOther == 0 ? "Nothing unread outside your modes" : "Open full Inbox"
        }()
        let arrivalsSummary: String? = {
            guard let arrivals else { return nil }
            var parts: [String] = []
            if !arrivals.line.isEmpty { parts.append(arrivals.line) }
            if let report = arrivals.classification_report, report.fallback > 0 {
                parts.append("\(report.fallback) provisional")
            }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        }()
        HomeSectionTitle("Everything else")
        HomeCard {
            HomeBundleRow(
                glyph: .inbox,
                title: "Everything else in Inbox",
                summary: sendersSummary,
                count: unreadOther,
                showsDivider: arrivals != nil
            ) {
                onNavigate(.mailbox(lensKind: "inbox", title: "Inbox"))
            }
            .accessibilityIdentifier("inbox.everythingElse")
            if let arrivals {
                HomeBundleRow(
                    glyph: .arrivals,
                    title: "Arrivals",
                    summary: arrivalsSummary ?? "Since \(arrivals.since_label)",
                    count: Int(arrivals.total),
                    showsDivider: false
                ) {
                    onNavigate(.arrivals(initialTab: "since"))
                }
                .accessibilityIdentifier("inbox.arrivalsRow")
            }
        }
    }

    @ViewBuilder
    private func pinnedAndRecent(_ data: MxrMessagesData) -> some View {
        let pinned = visible(data.pinned)
        let recent = visible(data.recent)
        if !pinned.isEmpty {
            HomeSectionTitle("Pinned")
            ForEach(pinned) { row in
                MessagesPersonRow(row: row, screen: screen, onNavigate: onNavigate)
            }
        }
        if !recent.isEmpty {
            HomeSectionTitle("Recent", actionTitle: "See everyone") { onNavigate(.messages) }
            ForEach(recent.prefix(Self.recentLimit)) { row in
                MessagesPersonRow(row: row, screen: screen, onNavigate: onNavigate)
            }
        }
    }
}
