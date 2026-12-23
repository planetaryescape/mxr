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

    struct ScanPreview: Identifiable {
        let id = UUID()
        let sinceDays: Int
        let summary: MxrDeliveryScanSummary
    }

    static let scanWindowDays = 90

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.openURL) private var openURL
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var load: ModeLoad<[MxrDelivery]> = .loading
    @State private var filter: Filter = .active
    @State private var hidden = ModeHiddenRows()
    @State private var scanPreview: ScanPreview?
    @State private var isPreparingScan = false
    @State private var isScanning = false
    @State private var permission: MxrPermissionRequired?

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
                Button {
                    guard store.hasCapability(MxrRemoteCapability.triage) else {
                        permission = store.permissionNeeded(MxrRemoteCapability.triage)
                        return
                    }
                    Task { await prepareScan() }
                } label: {
                    Label("Scan mail for deliveries", systemImage: MXGlyph.search.systemName)
                }
                .disabled(isPreparingScan || isScanning)
                .accessibilityIdentifier("deliveries.scan")
                Button("Refresh") { Task { await reload() } }
            }
        }
        .permissionSheet($permission)
        .sheet(item: $scanPreview) { preview in
            MXProofSheet(
                title: "Scan the last \(preview.sinceDays) days",
                explanation: DeliveryScanText.explanation(preview.summary),
                items: DeliveryScanText.items(preview.summary),
                applyTitle: "Scan and save",
                isApplying: isScanning,
                onApply: { Task { await commitScan(preview) } },
                onCancel: { scanPreview = nil }
            )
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
                    ModeFeedback.failed(store, error, "Could not bring \(title) back.")
                }
            }
            if keepsRow { await reload() }
        } catch {
            hidden.show(id)
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
            } else {
                ModeFeedback.failed(store, delivered ? "Could not mark \(title) delivered." : "Could not dismiss \(title).")
            }
        }
    }

    private func prepareScan() async {
        let days = Self.scanWindowDays
        if store.isSampleMode {
            scanPreview = ScanPreview(sinceDays: days, summary: SampleMailboxProvider.deliveryScanPreview())
            return
        }
        isPreparingScan = true
        defer { isPreparingScan = false }
        do {
            let summary = try await store.api.scanDeliveries(sinceDays: days, dryRun: true)
            guard summary.created + summary.updated > 0 else {
                ModeFeedback.done(store, "No new deliveries in the last \(days) days.", glyph: .deliveries)
                return
            }
            scanPreview = ScanPreview(sinceDays: days, summary: summary)
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
            } else {
                ModeFeedback.failed(store, "Could not check your mail for deliveries.")
            }
        }
    }

    private func commitScan(_ preview: ScanPreview) async {
        if store.isSampleMode {
            scanPreview = nil
            ModeFeedback.done(store, "Sample mail: nothing was saved.", glyph: .deliveries)
            return
        }
        isScanning = true
        defer { isScanning = false }
        do {
            let summary = try await store.api.scanDeliveries(sinceDays: preview.sinceDays, dryRun: false)
            scanPreview = nil
            ModeFeedback.done(store, DeliveryScanText.result(summary), glyph: .deliveries)
            await reload()
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                scanPreview = nil
                permission = needed
            } else {
                ModeFeedback.failed(store, "Could not scan your mail for deliveries.")
            }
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

enum DeliveryScanText {
    static func explanation(_ summary: MxrDeliveryScanSummary) -> String {
        "Checked \(ModeCount.plural(summary.scanned, "message")). Saving adds new deliveries and updates ones you already track. Some may be skipped after a closer check."
    }

    static func items(_ summary: MxrDeliveryScanSummary) -> [MXProofItem] {
        [
            MXProofItem(id: "created", primary: "New deliveries", trailing: String(summary.created)),
            MXProofItem(id: "updated", primary: "Updated deliveries", trailing: String(summary.updated))
        ]
    }

    static func result(_ summary: MxrDeliveryScanSummary) -> String {
        if summary.created + summary.updated == 0 {
            return "No new deliveries found."
        }
        var parts: [String] = []
        if summary.created > 0 { parts.append("added \(ModeCount.plural(summary.created, "delivery", "deliveries"))") }
        if summary.updated > 0 { parts.append("updated \(summary.updated)") }
        let text = parts.joined(separator: ", ")
        return text.prefix(1).uppercased() + text.dropFirst()
    }
}
