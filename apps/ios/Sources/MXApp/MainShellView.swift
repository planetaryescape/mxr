import SwiftUI

public struct MainShellView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion

    @State private var path: [AppRoute] = []
    @State private var searchSheetPath: [AppRoute] = []
    @State private var showsBoxes = false
    @State private var searchAfterBoxes: String?

    public init() {}

    private var showsBar: Bool {
        !store.isSelectingRows && (path.last?.showsShellBar ?? true)
    }

    private var activeMXToastBinding: Binding<MXToast?> {
        Binding(
            get: {
                guard let t = store.activeToast else { return nil }
                let glyph = MXGlyph.allCases.first { $0.systemName == t.glyphName } ?? .doneHere
                let countdown: MXToastCountdown? = t.isUndoSendCountdown
                    ? MXToastCountdown(window: t.duration) { secs in "Sending in \(secs)s" }
                    : nil
                return MXToast(
                    id: t.id,
                    message: t.message,
                    glyph: glyph,
                    undoTitle: t.canUndo ? "Undo" : nil,
                    countdown: countdown
                )
            },
            set: { newVal in
                if newVal == nil { store.dismissToast() }
            }
        )
    }

    public var body: some View {
        @Bindable var bindableStore = store

        NavigationStack(path: $path) {
            Group {
                if store.inboxLayout.opensInbox {
                    MailboxListView(
                        lensKind: "inbox",
                        title: "Inbox",
                        onNavigate: { path.append($0) },
                        onManageAccounts: openAccounts
                    )
                } else {
                    InboxHomeView(
                        onNavigate: { path.append($0) },
                        onManageAccounts: openAccounts
                    )
                }
            }
            .navigationDestination(for: AppRoute.self) { route in
                destinationView(for: route, path: $path)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if showsBar {
                ShellBottomBar(
                    onBoxes: { showsBoxes = true },
                    onSearch: { store.showSearchSheet = true }
                )
                .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(reduceMotion ? .linear(duration: MXMotion.fast) : MXMotion.easeOut(duration: MXMotion.fast), value: showsBar)
        .mxUndoToast(activeMXToastBinding, bottomPadding: showsBar ? 76 : 64) { _ in
            if let undo = store.activeToast?.onUndo {
                Task { await undo() }
            }
        }
        .onChange(of: store.pendingDeepLinkRoute, initial: true) { _, route in
            guard let route else { return }
            openDeepLink(route)
        }
        .onChange(of: store.inboxLayout) { _, layout in
            guard let route = path.last, layout.replacesWithInbox(route) else { return }
            path.removeAll()
        }
        .onChange(of: store.pendingHomeReset, initial: true) { _, reset in
            guard reset else { return }
            store.pendingHomeReset = false
            store.activeCompose = nil
            dismissOverlays()
            path.removeAll()
        }
        .sheet(isPresented: $showsBoxes, onDismiss: openSearchAfterBoxes) {
            BoxesSheet(
                onNavigate: { route in
                    showsBoxes = false
                    store.litRowID = nil
                    path = store.inboxLayout.path(to: route)
                },
                onManageAccounts: {
                    showsBoxes = false
                    openAccounts()
                },
                onSearch: { query in
                    searchAfterBoxes = query
                    showsBoxes = false
                }
            )
        }
        .sheet(item: shellComposeBinding) { trigger in
            ComposeSheetView(trigger: trigger)
        }
        .sheet(isPresented: $bindableStore.showSyncSheet) {
            SyncStatusSheet()
        }
        .sheet(isPresented: $bindableStore.showSearchSheet, onDismiss: { searchSheetPath.removeAll() }) {
            NavigationStack(path: $searchSheetPath) {
                SearchView(onNavigate: { searchSheetPath.append($0) })
                    .navigationDestination(for: AppRoute.self) { route in
                        destinationView(for: route, path: $searchSheetPath)
                    }
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Close") { store.showSearchSheet = false }
                                .foregroundStyle(theme.signal)
                        }
                    }
            }
            .background(theme.inkDesk.ignoresSafeArea())
            .sheet(item: $bindableStore.activeCompose) { trigger in
                ComposeSheetView(trigger: trigger)
            }
            .permissionSheet($bindableStore.permissionPrompt)
        }
        .sheet(item: shellPermissionBinding) { permission in
            PermissionNeededSheet(permission: permission) {}
        }
    }

    private var shellPermissionBinding: Binding<MxrPermissionRequired?> {
        Binding(
            get: { store.showSearchSheet ? nil : store.permissionPrompt },
            set: { store.permissionPrompt = $0 }
        )
    }

    private var shellComposeBinding: Binding<ComposeTrigger?> {
        Binding(
            get: { store.showSearchSheet ? nil : store.activeCompose },
            set: { store.activeCompose = $0 }
        )
    }

    @ViewBuilder
    private func destinationView(for route: AppRoute, path: Binding<[AppRoute]>) -> some View {
        let navigate: (AppRoute) -> Void = { path.wrappedValue.append($0) }
        switch route {
        case .thread(let threadID, let listIDs, let index):
            ThreadReaderView(
                threadID: threadID,
                listThreadIDs: listIDs,
                initialIndex: index,
                onNavigate: navigate
            )
        case .person(let personKey, let accountID, let initialTopicID):
            PersonPageView(
                personKey: personKey,
                accountID: accountID,
                initialTopicID: initialTopicID,
                onNavigate: navigate
            )
        case .todo(let todoID):
            TodoDetailView(todoID: todoID, onNavigate: navigate)
        case .readingItem(let itemKey, let listKeys, let index):
            NewsletterReaderView(
                itemKey: itemKey,
                listKeys: listKeys,
                initialIndex: index,
                onNavigate: navigate
            )
        case .record(let recordID):
            RecordDetailView(recordID: recordID, onNavigate: navigate)
        case .arrivals(let initialTab):
            ArrivalsView(initialTab: initialTab, onNavigate: navigate)
        case .updates:
            UpdatesView(onNavigate: navigate)
        case .archive:
            ArchiveView(
                onNavigate: navigate,
                onManageAccounts: openAccounts,
                showsAccountMenu: false
            )
        case .mailbox(let lensKind, let title, let labelID, let labelColor):
            MailboxListView(
                lensKind: lensKind,
                title: title,
                labelID: labelID,
                labelColor: labelColor,
                onNavigate: navigate,
                onManageAccounts: openAccounts,
                showsAccountMenu: false
            )
        case .settings:
            SettingsView()
        case .inboxLayout:
            InboxLayoutView()
        case .accounts:
            AccountsSettingsView()
        case .search:
            SearchView(onNavigate: navigate)
        case .messages:
            MessagesView(onNavigate: navigate, onManageAccounts: openAccounts)
        case .todos:
            TodosView(onNavigate: navigate, onManageAccounts: openAccounts)
        case .reading:
            ReadingView(onNavigate: navigate, onManageAccounts: openAccounts)
        case .screener:
            ScreenerView()
        case .rules:
            RulesListView(onNavigate: navigate)
        case .rule(let ruleID):
            RuleEditorView(ruleID: ruleID)
        case .accountDetail(let accountID):
            AccountDetailView(accountID: accountID)
        case .addAccount:
            AddAccountView()
        case .settingsSection(let section):
            SettingsSectionView(section: section)
        case .owed:
            OwedView(onNavigate: navigate)
        case .focus:
            FocusView(onNavigate: navigate)
        case .deliveries:
            DeliveriesView(onNavigate: navigate)
        case .promises:
            PromisesView(onNavigate: navigate)
        case .activity:
            ActivityView()
        case .analytics:
            AnalyticsListView(onNavigate: navigate)
        case .analyticsDashboard(let id):
            AnalyticsDashboardView(id: id, onNavigate: navigate)
        case .ask(let initialQuestion):
            AskView(initialQuestion: initialQuestion, onNavigate: navigate)
        case .sender(let email, let accountID, let name):
            SenderPageView(email: email, accountID: accountID, name: name, onNavigate: navigate)
        case .subscriptions:
            SubscriptionsView(onNavigate: navigate)
        case .jobs:
            JobsView()
        case .diagnostics:
            DiagnosticsView()
        case .invites:
            InvitesView(onNavigate: navigate)
        case .recovery:
            RecoveryView()
        }
    }

    private func openSearchAfterBoxes() {
        guard let query = searchAfterBoxes else { return }
        searchAfterBoxes = nil
        store.pendingSearchQuery = query
        store.showSearchSheet = true
    }

    private func openAccounts() {
        dismissOverlays()
        path = [.accounts]
    }

    private func dismissOverlays() {
        store.showSearchSheet = false
        store.showSyncSheet = false
        showsBoxes = false
    }

    private func openDeepLink(_ route: AppRoute) {
        store.pendingDeepLinkRoute = nil
        dismissOverlays()
        if path.last != route {
            path = store.inboxLayout.path(to: route)
        }
    }
}

private struct ReturnedRowModifier: ViewModifier {
    @Environment(AppStore.self) private var store
    @State private var origin: CGFloat?

    func body(content: Content) -> some View {
        content
            .onChange(of: store.litRowID) { _, _ in origin = nil }
            .onScrollPhaseChange { _, phase, context in
                if phase == .interacting, origin == nil, store.litRowID != nil {
                    origin = context.geometry.contentOffset.y + context.geometry.contentInsets.top
                }
            }
            .onScrollGeometryChange(for: Bool.self) { geometry in
                guard let origin else { return false }
                return abs(geometry.contentOffset.y + geometry.contentInsets.top - origin) > MXHit.min
            } action: { _, moved in
                if moved { store.litRowID = nil }
            }
    }
}

extension View {
    func mxReturnedRow() -> some View {
        modifier(ReturnedRowModifier())
    }
}

struct ShellBottomBar: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    let onBoxes: () -> Void
    let onSearch: () -> Void

    var body: some View {
        GlassEffectContainer(spacing: MXSpace.s) {
            HStack(spacing: MXSpace.s) {
                Button(action: onSearch) {
                    HStack(spacing: MXSpace.s) {
                        MXIcon(.search, size: .row)
                        Text("Search")
                            .mxFont(.body)
                        Spacer(minLength: 0)
                    }
                    .foregroundStyle(theme.text2)
                    .padding(.horizontal, MXSpace.l)
                    .frame(maxWidth: .infinity, minHeight: 52)
                    .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.interactive(), in: Capsule())
                .accessibilityLabel("Search mail")
                .accessibilityIdentifier("shell.search")

                Button(action: onBoxes) {
                    MXIcon(.boxes, size: .toolbar)
                        .foregroundStyle(theme.text1)
                        .frame(width: 52, height: 52)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.interactive(), in: Circle())
                .accessibilityLabel("Boxes")
                .accessibilityHint("Every mailbox, label and setting")
                .accessibilityIdentifier("shell.boxes")

                if store.hasCapability("mail_send") {
                    composeButton
                }
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.s)
        .padding(.bottom, MXSpace.xs)
        .background {
            theme.inkDesk
                .ignoresSafeArea(edges: .bottom)
                .overlay(alignment: .top) {
                    LinearGradient(colors: [theme.inkDesk.opacity(0), theme.inkDesk], startPoint: .top, endPoint: .bottom)
                        .frame(height: MXSpace.l)
                        .offset(y: -MXSpace.l)
                }
                .allowsHitTesting(false)
        }
    }

    private var composeButton: some View {
        Menu {
            Button {
                store.activeCompose = ComposeTrigger(kind: "new")
            } label: {
                Label("New message", systemImage: MXGlyph.compose.systemName)
            }
            if let latestDraft = store.drafts.first {
                Button {
                    store.activeCompose = ComposeTrigger(kind: "new", draftID: latestDraft.id)
                } label: {
                    Label(
                        "Resume: \(latestDraft.subject.isEmpty ? "Draft" : latestDraft.subject)",
                        systemImage: MXGlyph.drafts.systemName
                    )
                }
            }
        } label: {
            MXIcon(.compose, size: .toolbar)
                .foregroundStyle(theme.onSignal)
                .frame(width: 52, height: 52)
                .contentShape(Circle())
        } primaryAction: {
            MXHaptics.shared.screeningChoice()
            store.activeCompose = ComposeTrigger(kind: "new")
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.tint(theme.signal).interactive(), in: Circle())
        .accessibilityLabel("Compose")
        .accessibilityHint("Long press to resume a draft")
        .accessibilityIdentifier("shell.compose")
    }
}
