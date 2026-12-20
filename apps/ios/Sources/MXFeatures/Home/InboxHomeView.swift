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

    public var body: some View {
        @Bindable var sheets = screen
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Inbox")
                ModeCodeBanners(codes: store.codes)
                screenerBanner
                if let data = store.messagesData {
                    yourTurn(data)
                    bundles
                    pinnedAndRecent(data)
                } else if store.messagesLoadFailed {
                    MXErrorState(
                        title: "Could not load the people who wrote to you.",
                        stillWorks: "Your boxes and search still work.",
                        fixTitle: "Try again",
                        onFix: { Task { await store.refreshAll() } }
                    )
                    bundles
                } else {
                    bundles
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
                Button("Arrivals") { onNavigate(.arrivals(initialTab: "since")) }
                Button("Inbox and Boxes") { onNavigate(.inboxLayout) }
                Button("Sync status") { store.showSyncSheet = true }
                Button("About this page") { showsAbout = true }
            }
        }
        .mxOfflineBanner(store.isSampleMode ? nil : store.offlineBannerMessage)
        .mxLowTideWork(place: "messages", hasWork: !(store.messagesData?.your_turn.isEmpty ?? true))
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
            Text("People who wrote to you sit at the top, one row per person. Updates, Reading, Archive and To do wait in their own bundles, so they never push a person down.")
        }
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
                            MXAvatar(name: item.sender_name ?? item.sender_email, size: MXSize.modeTile)
                                .overlay(Circle().strokeBorder(theme.inkLamp, lineWidth: 2))
                        }
                    }
                    VStack(alignment: .leading, spacing: MXSpace.xxs) {
                        Text(senders.count == 1 ? "New sender" : "\(senders.count) new senders")
                            .mxFont(.bodyStrong)
                            .foregroundStyle(theme.text1)
                        Text(senders.prefix(2).map { $0.sender_name ?? $0.sender_email }.joined(separator: ", "))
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
    private func yourTurn(_ data: MxrMessagesData) -> some View {
        let rows = visible(data.your_turn)
        if rows.isEmpty {
            MXEmptyState(
                title: "You're all caught up.",
                next: "No one is waiting on a reply from you.",
                lowTidePlace: "messages",
                lowTideSize: .small
            )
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
            items.append((.updates, "Updates", names.isEmpty ? nil : names.joined(separator: ", "), store.updatesUnseenCount, .updates))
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
            items.append((.todo, "To do", todos.now.first?.title ?? todos.headline, todos.now.count, .todos))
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
        } else if pinned.isEmpty {
            Button {
                onNavigate(.messages)
            } label: {
                Text("See everyone you write with")
                    .mxFont(.control)
                    .foregroundStyle(theme.signal)
                    .frame(maxWidth: .infinity, minHeight: MXHit.min)
            }
            .buttonStyle(.plain)
            .padding(.top, MXSpace.l)
        }
    }
}
