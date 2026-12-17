import SwiftUI

public struct DeliveriesView: View {
    enum Filter: String, Hashable {
        case active
        case delivered
        case all
    }

    private struct LoadKey: Hashable {
        let filter: Filter
        let accountID: String?
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.openURL) private var openURL
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var load: ModeLoad<[MxrDelivery]> = .loading
    @State private var filter: Filter = .active
    @State private var hidden = ModeHiddenRows()

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: (() -> Void)?

    public init(onNavigate: @escaping (AppRoute) -> Void, onManageAccounts: (() -> Void)? = nil) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
    }

    private var rows: [MxrDelivery] {
        (load.value ?? []).filter { !hidden.contains($0.id) }
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Deliveries", detail: load.value.map { _ in ModeCount.plural(rows.count, "parcel") })
                MXSegmentedControl(selection: $filter, segments: [
                    MXSegment(.active, title: "On the way"),
                    MXSegment(.delivered, title: "Delivered"),
                    MXSegment(.all, title: "All")
                ])
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.s)
                .accessibilityIdentifier("deliveries.filter")
                content
            }
            .padding(.bottom, 140)
            .environment(swipeCoordinator)
        }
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
        .task(id: LoadKey(filter: filter, accountID: store.selectedAccountID)) { await reload(resetting: true) }
    }

    @ViewBuilder
    private var content: some View {
        switch load {
        case .loading:
            MXSkeletonList(isLoading: true, rowCount: 4) { EmptyView() }
        case .failed(let error):
            ModeLoadFailureView(place: "Deliveries", error: error) { Task { await reload() } }
        case .loaded:
            if rows.isEmpty {
                MXEmptyState(
                    title: filter == .active ? "Nothing on the way." : "No deliveries.",
                    next: "Shipping emails are picked up after each sync."
                )
            } else {
                ForEach(rows) { delivery in deliveryRow(delivery) }
            }
        }
    }

    private func statusTone(_ status: String) -> MXTone {
        switch DeliveryText.tone(status) {
        case .attention: .cue
        case .done: .ok
        case .normal: .secondary
        }
    }

    private func deliveryRow(_ delivery: MxrDelivery) -> some View {
        let edges = rowEdges(delivery)
        let title = DeliveryText.title(delivery)
        let eta = DeliveryText.eta(delivery)
        let status = DeliveryText.status(delivery.status)
        return MXSwipeRow(id: delivery.id, leading: edges.leading, trailing: edges.trailing) {
            Button {
                open(delivery)
            } label: {
                MXRow(
                    primary: title,
                    secondary: DeliveryText.detail(delivery),
                    status: ModeText.joined([status, eta]),
                    statusTone: statusTone(delivery.status),
                    accessibilityLabel: ModeText.joined([title, status, eta, DeliveryText.detail(delivery)])
                ) {
                    MXIcon(.deliveries, size: .row)
                        .foregroundStyle(theme.text2)
                } trail: {
                    if store.isMixingAccounts {
                        MXAccountMark(tag: store.accountTag(for: delivery.account_id), slot: store.accountSlot(for: delivery.account_id))
                    }
                    if delivery.trackingLink != nil {
                        MXIcon(.openExternal, size: .meta)
                            .foregroundStyle(theme.text3)
                    }
                }
            }
            .buttonStyle(.mxRow)
            .accessibilityIdentifier("deliveries.row.\(delivery.id)")
        }
        .contextMenu {
            if let link = delivery.trackingLink {
                Button {
                    openURL(link)
                } label: {
                    Label("Track in Safari", systemImage: MXGlyph.openExternal.systemName)
                }
            }
            if let threadID = delivery.thread_id {
                Button {
                    onNavigate(.thread(threadID: threadID))
                } label: {
                    Label("Open email", systemImage: MXGlyph.inbox.systemName)
                }
            }
            MXSwipeActionButtons(leading: nil, trailing: edges.trailing)
        }
    }

    private func open(_ delivery: MxrDelivery) {
        if let link = delivery.trackingLink {
            openURL(link)
        } else if let threadID = delivery.thread_id {
            onNavigate(.thread(threadID: threadID))
        }
    }

    private func rowEdges(_ delivery: MxrDelivery) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        var leading: MXSwipeEdge?
        if let threadID = delivery.thread_id {
            leading = MXSwipeEdge(short: MXSwipeAction(id: "email", title: "Open email", glyph: .inbox, tone: .neutral, opensSheet: true, removesRow: false) {
                onNavigate(.thread(threadID: threadID))
            })
        }
        guard store.hasCapability("mail_triage") else { return (leading, nil) }
        let dismiss = MXSwipeAction(id: "dismiss", title: "Dismiss", glyph: .close, tone: .neutral) {
            Task { await close(delivery, delivered: false) }
        }
        guard delivery.delivered_at == nil else {
            return (leading, MXSwipeEdge(short: dismiss))
        }
        let delivered = MXSwipeAction(id: "delivered", title: "Delivered", glyph: .check, tone: .signal) {
            Task { await close(delivery, delivered: true) }
        }
        return (leading, MXSwipeEdge(short: delivered, long: dismiss))
    }

    private func close(_ delivery: MxrDelivery, delivered: Bool) async {
        let id = delivery.id
        let title = DeliveryText.title(delivery)
        let hidden = hidden
        let store = store
        let keepsRow = delivered && filter == .all
        if !keepsRow { hidden.hide(id) }
        let message = delivered ? "Marked delivered: \(title)" : "Dismissed: \(title)"
        if store.isSampleMode {
            ModeFeedback.done(store, message, glyph: delivered ? .check : .close) { hidden.show(id) }
            return
        }
        do {
            if delivered {
                try await store.api.resolveDelivery(id: id)
            } else {
                try await store.api.dismissDelivery(id: id)
            }
            ModeFeedback.done(store, message, glyph: delivered ? .check : .close) {
                do {
                    try await store.api.reopenDelivery(id: id)
                    hidden.show(id)
                } catch {
                    ModeFeedback.failed(store, "Could not bring \(title) back.")
                }
            }
            if keepsRow { await reload() }
        } catch {
            hidden.show(id)
            ModeFeedback.failed(store, delivered ? "Could not mark \(title) delivered." : "Could not dismiss \(title).")
        }
    }

    private func reload(resetting: Bool = false) async {
        if store.isSampleMode {
            hidden.reset()
            load = .loaded(SampleMailboxProvider.deliveries(filter: filter.rawValue))
            return
        }
        if resetting || load.value == nil { load = .loading }
        do {
            let deliveries = try await store.api.fetchDeliveries(filter: filter.rawValue, accountID: store.selectedAccountID)
            hidden.reset()
            load = .loaded(deliveries)
        } catch is CancellationError {
            return
        } catch {
            if load.value == nil {
                load = .failed(ModeLoadError(error, isOffline: store.isOffline))
            } else {
                ModeFeedback.failed(store, "Could not refresh Deliveries.")
            }
        }
    }
}
