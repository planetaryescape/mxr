import SwiftUI

public struct AnalyticsListView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var permission: MxrPermissionRequired?

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: (() -> Void)?

    public init(onNavigate: @escaping (AppRoute) -> Void, onManageAccounts: (() -> Void)? = nil) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Analytics", detail: ModeCount.plural(AnalyticsDashboard.allCases.count, "dashboard"))
                ForEach(AnalyticsDashboard.allCases) { dashboard in
                    Button {
                        onNavigate(.analyticsDashboard(id: dashboard.rawValue))
                    } label: {
                        MXRow(
                            primary: dashboard.title,
                            secondary: dashboard.summary,
                            isUnread: true,
                            accessibilityLabel: "\(dashboard.title). \(dashboard.summary)"
                        ) {
                            MXIcon(dashboard.glyph, size: .row)
                                .foregroundStyle(theme.text2)
                        } trail: {
                            MXIcon(.chevronRight, size: .meta)
                                .foregroundStyle(theme.text3)
                        }
                    }
                    .buttonStyle(.mxRow)
                    .accessibilityIdentifier("analytics.dashboard.\(dashboard.rawValue)")
                }
            }
            .padding(.bottom, 140)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ModeRootToolbar(onManageAccounts: onManageAccounts) {
                AnalyticsRebuildButton(permission: $permission)
            }
        }
        .permissionSheet($permission)
        .mxOfflineBanner(store.offlineBannerMessage)
    }
}

struct AnalyticsRebuildButton: View {
    @Environment(AppStore.self) private var store
    @Binding var permission: MxrPermissionRequired?

    var body: some View {
        Button("Rebuild analytics") {
            guard store.hasCapability(MxrRemoteCapability.triage) else {
                permission = store.permissionNeeded(MxrRemoteCapability.triage)
                return
            }
            Task { await rebuild() }
        }
        .accessibilityIdentifier("analytics.rebuild")
    }

    private func rebuild() async {
        if store.isSampleMode {
            ModeFeedback.done(store, "Sample mail: analytics are already up to date.", glyph: .analytics)
            return
        }
        do {
            try await store.api.rebuildAnalytics()
            ModeFeedback.done(store, "Analytics rebuild started", glyph: .analytics)
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            let failure = ModeLoadError(error, isOffline: store.isOffline)
            ModeFeedback.failed(store, failure.kind == .hostOnly ? failure.title(for: "Rebuild") : "Could not rebuild analytics.")
        }
    }
}

public struct AnalyticsDashboardView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var range: AnalyticsRange = .quarter
    @State private var refresh = 0
    @State private var permission: MxrPermissionRequired?

    private let dashboard: AnalyticsDashboard?
    private let onNavigate: (AppRoute) -> Void

    public init(id: String, onNavigate: @escaping (AppRoute) -> Void) {
        self.dashboard = AnalyticsDashboard(rawValue: id)
        self.onNavigate = onNavigate
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let dashboard {
                    header(dashboard)
                    content(dashboard)
                } else {
                    MXEmptyState(title: "No such dashboard.", next: "Go back and pick one from Analytics.")
                }
            }
            .padding(.bottom, 80)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .refreshable { refresh += 1 }
        .mxInlineTitle(dashboard?.title ?? "Analytics")
        .toolbar {
            if let dashboard {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        if dashboard.isRanged {
                            Picker("Time range", selection: $range) {
                                ForEach(AnalyticsRange.allCases, id: \.self) { option in
                                    Text(option.title).tag(option)
                                }
                            }
                        }
                        Button("Refresh") { refresh += 1 }
                        AnalyticsRebuildButton(permission: $permission)
                    } label: {
                        MXIcon(.more, size: .toolbar)
                            .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                            .contentShape(Rectangle())
                    }
                    .accessibilityLabel("Dashboard menu")
                    .accessibilityIdentifier("analytics.menu")
                }
            }
        }
        .permissionSheet($permission)
        .mxOfflineBanner(store.offlineBannerMessage)
    }

    private func header(_ dashboard: AnalyticsDashboard) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            Text(dashboard.summary)
                .mxFont(.body)
                .foregroundStyle(theme.text2)
            if dashboard.isRanged {
                Menu {
                    Picker("Time range", selection: $range) {
                        ForEach(AnalyticsRange.allCases, id: \.self) { option in
                            Text(option.title).tag(option)
                        }
                    }
                } label: {
                    HStack(spacing: MXSpace.xs) {
                        Text("Last \(range.title)")
                        MXIcon(.chevronDown, size: .meta)
                    }
                    .mxFont(.meta)
                    .foregroundStyle(theme.signal)
                    .frame(minHeight: MXHit.min)
                }
                .accessibilityLabel("Time range, last \(range.title)")
                .accessibilityIdentifier("analytics.range")
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.s)
        .padding(.bottom, MXSpace.s)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func content(_ dashboard: AnalyticsDashboard) -> some View {
        switch dashboard {
        case .storage:
            StorageDashboardView(range: range, refresh: refresh)
        case .stale:
            StaleDashboardView(range: range, refresh: refresh, onNavigate: onNavigate)
        case .contacts:
            ContactsDashboardView(refresh: refresh)
        case .cadence:
            CadenceDashboardView(refresh: refresh)
        case .responseTime:
            ResponseTimeDashboardView(range: range, refresh: refresh)
        case .subscriptions:
            SubscriptionsDashboardView(refresh: refresh)
        case .searchGroups:
            SearchGroupsDashboardView(refresh: refresh)
        case .wrapped:
            WrappedDashboardView(range: range, refresh: refresh, onNavigate: onNavigate)
        }
    }
}
