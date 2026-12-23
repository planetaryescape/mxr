import SwiftUI

public struct SubscriptionsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let onNavigate: (AppRoute) -> Void

    @AppStorage("mxr.subscriptions.sort") private var sortRaw: String = MxrSubscriptionSort.volume.rawValue
    @State private var items: [MxrSubscription]?
    @State private var isLoading = false
    @State private var loadError: String?
    @State private var unsubscribeTarget: UnsubscribeTarget?
    @State private var swipeCoordinator = MXSwipeCoordinator()

    public init(onNavigate: @escaping (AppRoute) -> Void) {
        self.onNavigate = onNavigate
    }

    private var sort: MxrSubscriptionSort { MxrSubscriptionSort(rawValue: sortRaw) ?? .volume }

    private var sortBinding: Binding<MxrSubscriptionSort> {
        Binding(get: { sort }, set: { sortRaw = $0.rawValue })
    }

    private var headerDetail: String? {
        guard let items else { return nil }
        return MailText.plural(items.count, "sender")
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Subscriptions", detail: headerDetail)
                Text("Newsletters and other bulk senders. Unsubscribe uses the newest email's unsubscribe link.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.bottom, MXSpace.s)
                MXSegmentedControl(
                    selection: sortBinding,
                    segments: MxrSubscriptionSort.allCases.map { MXSegment($0, title: $0.title) }
                )
                .accessibilityLabel("Sort")
                .accessibilityIdentifier("subscriptions.sort")
                .padding(.horizontal, MXSpace.pageX)
                .padding(.bottom, MXSpace.s)
                MXSkeletonList(isLoading: items == nil && isLoading, rowCount: 8, hasLead: true) {
                    content
                }
            }
            .padding(.bottom, 140)
        }
        .environment(swipeCoordinator)
        .mxReturnedRow()
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .mxOfflineBanner(store.offlineBannerMessage)
        .refreshable { await load() }
        .task(id: store.selectedAccountID) { await load() }
        .sheet(item: $unsubscribeTarget) { target in
            UnsubscribeSenderSheet(target: target) { result in
                store.announceUnsubscribe(result, name: target.name)
                Task { await load() }
            }
        }
    }

    @ViewBuilder
    private var content: some View {
        if let items {
            if items.isEmpty {
                MXEmptyState(
                    title: "No subscriptions found.",
                    next: "Mailing-list senders show here once their mail syncs."
                )
            } else {
                ForEach(sort.sorted(items)) { item in
                    row(item)
                    MXHairline()
                        .padding(.leading, MXSpace.rowX + MXSpace.leadW + MXSpace.leadGap)
                }
            }
        } else if let loadError {
            MXErrorState(
                title: "Subscriptions did not load.",
                stillWorks: "Reading and search still work.",
                fixTitle: "Try again",
                onFix: { Task { await load() } },
                details: loadError
            )
        }
    }

    private func row(_ item: MxrSubscription) -> some View {
        let unsubscribe = MXSwipeAction(id: "unsubscribe", title: "Unsubscribe", glyph: .unsubscribe, tone: .danger, opensSheet: true, removesRow: false) {
            unsubscribeTarget = target(for: item)
        }
        let trailing = MXSwipeEdge(short: unsubscribe)
        return MXSwipeRow(id: item.id, leading: nil, trailing: trailing) {
            Button {
                store.litRowID = item.id
                onNavigate(.sender(email: item.sender_email, accountID: item.account_id, name: item.sender_name))
            } label: {
                MXRow(
                    primary: item.displayName,
                    secondary: secondary(for: item),
                    isUnread: item.unread,
                    isLit: store.litRowID == item.id
                ) {
                    MXAvatar(name: item.displayName)
                } trail: {
                    if store.isMixingAccounts {
                        MXAccountMark(tag: store.accountTag(for: item.account_id), slot: store.accountSlot(for: item.account_id))
                    }
                    MXRowTime(MXDate.compact(item.latest_date))
                }
            }
            .buttonStyle(.mxRow)
            .accessibilityIdentifier("subscriptions.row.\(item.sender_email)")
        }
        .contextMenu {
            Button {
                onNavigate(.thread(threadID: item.latest_thread_id))
            } label: {
                Label("Open latest email", systemImage: MXGlyph.inbox.systemName)
            }
            Button {
                store.pendingSearchQuery = "from:\(item.sender_email)"
                onNavigate(.search)
            } label: {
                Label("Search their mail", systemImage: MXGlyph.search.systemName)
            }
            Button(role: .destructive) {
                unsubscribeTarget = target(for: item)
            } label: {
                Label("Unsubscribe", systemImage: MXGlyph.unsubscribe.systemName)
            }
        }
    }

    private func secondary(for item: MxrSubscription) -> String {
        [
            MailText.plural(Int(item.message_count), "email"),
            item.openRateText,
            item.latest_subject.isEmpty ? "No subject" : item.latest_subject
        ]
        .compactMap { $0 }
        .joined(separator: " · ")
    }

    private func target(for item: MxrSubscription) -> UnsubscribeTarget {
        UnsubscribeTarget(address: item.sender_email, name: item.displayName, accountID: item.account_id)
    }

    private func load() async {
        if store.isSampleMode {
            items = SampleSenders.subscriptions()
            loadError = nil
            return
        }
        isLoading = true
        defer { isLoading = false }
        do {
            items = try await store.api.fetchSubscriptions(accountID: store.selectedAccountID)
            loadError = nil
        } catch {
            loadError = error.localizedDescription
            if items != nil {
                store.showToast(UndoToastState(message: "Could not refresh subscriptions. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
            }
        }
    }
}
