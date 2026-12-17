import SwiftUI

public struct MainShellView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    @State private var nowPath: [AppRoute] = []
    @State private var messagesPath: [AppRoute] = []
    @State private var todoPath: [AppRoute] = []
    @State private var fourthPath: [AppRoute] = []
    @State private var morePath: [AppRoute] = []
    @State private var searchSheetPath: [AppRoute] = []

    public init() {}

    private var activeTabSelection: Binding<MxrTab> {
        Binding(
            get: { store.selectedTab },
            set: { newTab in
                if newTab == store.selectedTab {
                    popToRoot(tab: newTab)
                } else {
                    store.selectedTab = newTab
                }
            }
        )
    }

    private var showComposeFloat: Bool {
        switch store.selectedTab {
        case .now: return nowPath.isEmpty
        case .messages: return messagesPath.isEmpty
        case .todo: return todoPath.isEmpty
        case .reading:
            return store.fourthTab == .inbox && fourthPath.isEmpty
        case .more:
            if case .mailbox = morePath.last { return true }
            return false
        case .search:
            return false
        }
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

        TabView(selection: activeTabSelection) {
            Tab("Now", systemImage: MXGlyph.now.systemName, value: MxrTab.now) {
                NavigationStack(path: $nowPath) {
                    NowView(
                        onNavigate: { nowPath.append($0) },
                        onManageAccounts: openAccounts
                    )
                    .navigationDestination(for: AppRoute.self) { route in
                        destinationView(for: route, path: $nowPath)
                    }
                    .toolbar(tabBarVisibility(for: nowPath), for: .tabBar)
                }
            }

            Tab("Messages", systemImage: MXGlyph.messages.systemName, value: MxrTab.messages) {
                NavigationStack(path: $messagesPath) {
                    MessagesView(
                        onNavigate: { messagesPath.append($0) },
                        onManageAccounts: openAccounts
                    )
                    .navigationDestination(for: AppRoute.self) { route in
                        destinationView(for: route, path: $messagesPath)
                    }
                    .toolbar(tabBarVisibility(for: messagesPath), for: .tabBar)
                }
            }

            Tab("To do", systemImage: MXGlyph.todo.systemName, value: MxrTab.todo) {
                NavigationStack(path: $todoPath) {
                    TodosView(
                        onNavigate: { todoPath.append($0) },
                        onManageAccounts: openAccounts
                    )
                    .navigationDestination(for: AppRoute.self) { route in
                        destinationView(for: route, path: $todoPath)
                    }
                    .toolbar(tabBarVisibility(for: todoPath), for: .tabBar)
                }
            }

            Tab(store.fourthTab.title, systemImage: fourthTabGlyph.systemName, value: MxrTab.reading) {
                NavigationStack(path: $fourthPath) {
                    fourthTabRootView(path: $fourthPath)
                        .navigationDestination(for: AppRoute.self) { route in
                            destinationView(for: route, path: $fourthPath)
                        }
                        .toolbar(tabBarVisibility(for: fourthPath), for: .tabBar)
                }
            }

            Tab("More", systemImage: MXGlyph.more.systemName, value: MxrTab.more) {
                NavigationStack(path: $morePath) {
                    MoreRootView(onNavigate: { morePath.append($0) })
                        .navigationDestination(for: AppRoute.self) { route in
                            destinationView(for: route, path: $morePath)
                        }
                        .toolbar(tabBarVisibility(for: morePath), for: .tabBar)
                }
            }
        }
        .tabBarMinimizeBehavior(.onScrollDown)
        .overlay(alignment: .bottomTrailing) {
            if showComposeFloat && store.hasCapability("mail_send") {
                MXComposeFloat(isHidden: false) {
                    store.activeCompose = ComposeTrigger(kind: "new")
                } menu: {
                    Button("New message") {
                        store.activeCompose = ComposeTrigger(kind: "new")
                    }
                    if store.accounts.count > 1 {
                        Divider()
                        ForEach(store.accounts) { acc in
                            Button("From \(acc.name) (\(acc.email))") {
                                store.activeCompose = ComposeTrigger(kind: "new")
                            }
                        }
                    }
                    if let latestDraft = store.drafts.first {
                        Divider()
                        Button("Resume: \(latestDraft.subject.isEmpty ? "Draft" : latestDraft.subject)") {
                            store.activeCompose = ComposeTrigger(kind: "new", draftID: latestDraft.id)
                        }
                    }
                }
                .padding(.trailing, MXSpace.pageX)
                .padding(.bottom, store.activeToast != nil ? 128 : 68)
            }
        }
        .mxUndoToast(activeMXToastBinding, bottomPadding: 64) { _ in
            if let undo = store.activeToast?.onUndo {
                Task { await undo() }
            }
        }
        .onChange(of: store.pendingDeepLinkRoute, initial: true) { _, route in
            guard let route else { return }
            openDeepLink(route)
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
        }
    }

    private var shellComposeBinding: Binding<ComposeTrigger?> {
        Binding(
            get: { store.showSearchSheet ? nil : store.activeCompose },
            set: { store.activeCompose = $0 }
        )
    }

    private var fourthTabGlyph: MXGlyph {
        switch store.fourthTab {
        case .reading: return .reading
        case .updates: return .updates
        case .archive: return .archive
        case .inbox: return .inbox
        }
    }

    @ViewBuilder
    private func fourthTabRootView(path: Binding<[AppRoute]>) -> some View {
        switch store.fourthTab {
        case .reading:
            ReadingView(onNavigate: { path.wrappedValue.append($0) }, onManageAccounts: openAccounts)
        case .updates:
            UpdatesView(onNavigate: { path.wrappedValue.append($0) })
        case .archive:
            ArchiveView(onNavigate: { path.wrappedValue.append($0) }, onManageAccounts: openAccounts)
        case .inbox:
            MailboxListView(
                lensKind: "inbox",
                title: "Inbox",
                onNavigate: { path.wrappedValue.append($0) },
                onManageAccounts: openAccounts
            )
        }
    }

    @ViewBuilder
    private func destinationView(for route: AppRoute, path: Binding<[AppRoute]>) -> some View {
        switch route {
        case .thread(let threadID, let listIDs, let index):
            ThreadReaderView(
                threadID: threadID,
                listThreadIDs: listIDs,
                initialIndex: index,
                onNavigate: { path.wrappedValue.append($0) }
            )
        case .person(let personKey, let accountID, let initialTopicID):
            PersonPageView(
                personKey: personKey,
                accountID: accountID,
                initialTopicID: initialTopicID,
                onNavigate: { path.wrappedValue.append($0) }
            )
        case .todo(let todoID):
            TodoDetailView(todoID: todoID, onNavigate: { path.wrappedValue.append($0) })
        case .readingItem(let itemKey, let listKeys, let index):
            NewsletterReaderView(
                itemKey: itemKey,
                listKeys: listKeys,
                initialIndex: index,
                onNavigate: { path.wrappedValue.append($0) }
            )
        case .record(let recordID):
            RecordDetailView(recordID: recordID, onNavigate: { path.wrappedValue.append($0) })
        case .arrivals(let initialTab):
            ArrivalsView(initialTab: initialTab, onNavigate: { path.wrappedValue.append($0) })
        case .updates:
            UpdatesView(onNavigate: { path.wrappedValue.append($0) })
        case .archive:
            ArchiveView(
                onNavigate: { path.wrappedValue.append($0) },
                onManageAccounts: openAccounts,
                showsAccountMenu: false
            )
        case .mailbox(let lensKind, let title, let labelID, let labelColor):
            MailboxListView(
                lensKind: lensKind,
                title: title,
                labelID: labelID,
                labelColor: labelColor,
                onNavigate: { path.wrappedValue.append($0) },
                onManageAccounts: openAccounts,
                showsAccountMenu: false
            )
        case .settings:
            SettingsView()
        case .accounts:
            AccountsSettingsView()
        case .search:
            SearchView(onNavigate: { path.wrappedValue.append($0) })
        }
    }

    private func tabBarVisibility(for path: [AppRoute]) -> Visibility {
        path.last?.hidesTabBar == true ? .hidden : .automatic
    }

    private func openAccounts() {
        store.showSearchSheet = false
        store.selectedTab = .more
        morePath = [.accounts]
    }

    private func openDeepLink(_ route: AppRoute) {
        store.pendingDeepLinkRoute = nil
        store.showSearchSheet = false
        store.showSyncSheet = false
        store.selectedTab = .now
        if nowPath.last != route {
            nowPath.append(route)
        }
    }

    private func popToRoot(tab: MxrTab) {
        switch tab {
        case .now: nowPath.removeAll()
        case .messages: messagesPath.removeAll()
        case .todo: todoPath.removeAll()
        case .reading: fourthPath.removeAll()
        case .more: morePath.removeAll()
        case .search: searchSheetPath.removeAll()
        }
    }
}

public struct MoreRootView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    public let onNavigate: (AppRoute) -> Void

    public init(onNavigate: @escaping (AppRoute) -> Void) {
        self.onNavigate = onNavigate
    }

    private var userLabels: [MxrSidebarItem] {
        store.mailboxCache["inbox"]?.sidebar?.sections
            .first(where: { $0.id == "labels" })?.items ?? []
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("More")
                MXSectionHeader("Modes")
                if store.fourthTab != .updates {
                    moreRow(
                        glyph: .updates,
                        title: "Updates",
                        meta: store.updatesData?.cut.label
                    ) { onNavigate(.updates) }
                }
                if store.fourthTab != .archive {
                    moreRow(
                        glyph: .archive,
                        title: "Archive",
                        meta: store.recordsData.map { "\($0.total)" }
                    ) { onNavigate(.archive) }
                }
                if store.fourthTab != .reading {
                    moreRow(
                        glyph: .reading,
                        title: "Reading",
                        meta: nil
                    ) { onNavigate(.mailbox(lensKind: "reading", title: "Reading")) }
                }
                moreRow(
                    glyph: .arrivals,
                    title: "Arrivals",
                    meta: store.arrivalsData.map { "\($0.total) since \($0.since_label)" }
                ) { onNavigate(.arrivals(initialTab: "since")) }

                MXHairline().padding(.top, MXSpace.m)
                MXSectionHeader("Mail")

                moreRow(
                    glyph: .inbox,
                    title: "Inbox",
                    meta: store.mailboxCache["inbox"].map { "\($0.mailbox.counts.total)" }
                ) { onNavigate(.mailbox(lensKind: "inbox", title: "Inbox")) }

                moreRow(glyph: .star, title: "Starred", meta: nil) {
                    onNavigate(.mailbox(lensKind: "starred", title: "Starred"))
                }
                moreRow(glyph: .sent, title: "Sent", meta: nil) {
                    onNavigate(.mailbox(lensKind: "sent", title: "Sent"))
                }
                moreRow(
                    glyph: .drafts,
                    title: "Drafts",
                    meta: store.drafts.isEmpty ? nil : "\(store.drafts.count)"
                ) {
                    onNavigate(.mailbox(lensKind: "drafts", title: "Drafts"))
                }
                moreRow(
                    glyph: .snooze,
                    title: "Snoozed",
                    meta: store.snoozed.isEmpty ? nil : "\(store.snoozed.count)"
                ) {
                    onNavigate(.mailbox(lensKind: "snoozed", title: "Snoozed"))
                }
                moreRow(glyph: .replyLater, title: "Reply later", meta: nil) {
                    onNavigate(.mailbox(lensKind: "reply_later", title: "Reply later"))
                }
                moreRow(glyph: .allMail, title: "All mail", meta: nil) {
                    onNavigate(.mailbox(lensKind: "all_mail", title: "All mail"))
                }
                moreRow(glyph: .trash, title: "Trash", meta: nil) {
                    onNavigate(.mailbox(lensKind: "trash", title: "Trash"))
                }

                if !userLabels.isEmpty {
                    MXHairline().padding(.top, MXSpace.m)
                    MXSectionHeader("Labels")
                    ForEach(userLabels) { label in
                        Button {
                            onNavigate(.mailbox(
                                lensKind: "label",
                                title: label.label,
                                labelID: label.lens.labelId ?? label.id,
                                labelColor: label.color
                            ))
                        } label: {
                            HStack(spacing: MXSpace.m) {
                                MXLabelSquare(labelSwiftColor(label.color))
                                    .frame(width: 24)
                                Text(label.label)
                                    .mxFont(.body)
                                    .foregroundStyle(theme.text1)
                                Spacer()
                                if label.unread > 0 {
                                    Text("\(label.unread)")
                                        .mxFont(.meta)
                                        .foregroundStyle(theme.text3)
                                }
                            }
                            .padding(.horizontal, MXSpace.pageX)
                            .frame(minHeight: 48)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.mxRow)
                    }
                }

                MXHairline().padding(.top, MXSpace.m)

                moreRow(glyph: .settings, title: "Settings", meta: nil) {
                    onNavigate(.settings)
                }
                moreRow(
                    glyph: .accounts,
                    title: "Accounts",
                    meta: "\(store.accounts.count)"
                ) {
                    onNavigate(.accounts)
                }

                if store.isSampleMode {
                    MXHairline().padding(.top, MXSpace.m)
                    MXPrimaryButton("Connect your server", fullWidth: true) {
                        Task { await store.signOut() }
                    }
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.vertical, MXSpace.l)
                }
            }
            .padding(.bottom, 140)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                RootSearchButton()
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
    }

    private func moreRow(glyph: MXGlyph, title: String, meta: String?, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: MXSpace.m) {
                MXIcon(glyph, size: .row)
                    .foregroundStyle(theme.text2)
                    .frame(width: 24)
                Text(title)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                Spacer()
                if let meta, !meta.isEmpty {
                    Text(meta)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .frame(minHeight: 48)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
    }

    private func labelSwiftColor(_ hex: String?) -> Color {
        MailColor.label(hex, fallback: theme.signal)
    }
}
