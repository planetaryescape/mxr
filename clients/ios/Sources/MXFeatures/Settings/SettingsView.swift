import SwiftUI
import UIKit
import UserNotifications

public struct SettingsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var showSignOutProof: Bool = false

    public init() {}

    public var body: some View {
        @Bindable var bindableStore = store

        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                systemRow(
                    .boxes,
                    title: "Inbox and Boxes",
                    detail: store.inboxLayout.opensInbox ? "Inbox by date" : "Inbox grouped by person",
                    route: .inboxLayout,
                    id: "inboxLayout"
                )
                .padding(.vertical, MXSpace.s)
                MXHairline()
                MXSectionHeader("Appearance")

                VStack(alignment: .leading, spacing: MXSpace.m) {
                    HStack(spacing: MXSpace.m) {
                        ForEach(MXThemeID.allCases, id: \.self) { id in
                            themeSwatch(id)
                        }
                    }

                    Toggle(isOn: Binding(
                        get: { store.themeMode == .system },
                        set: { on in store.themeModeRaw = on ? MXThemeMode.system.rawValue : MXThemeMode.midnight.rawValue }
                    )) {
                        Text("Match system appearance")
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                    }
                    .tint(theme.signal)

                    VStack(alignment: .leading, spacing: MXSpace.xs) {
                        Text("Density")
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                        MXSegmentedControl(
                            selection: $bindableStore.densityRaw,
                            segments: [
                                MXSegment(MXDensity.compact.rawValue, title: "Compact"),
                                MXSegment(MXDensity.regular.rawValue, title: "Regular"),
                                MXSegment(MXDensity.comfortable.rawValue, title: "Comfortable")
                            ]
                        )
                    }

                    Toggle("Show snippet in Inbox", isOn: $bindableStore.showInboxSnippet)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .tint(theme.signal)

                    HStack {
                        Text("App icon")
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                        Spacer()
                        HStack(spacing: MXSpace.s) {
                            iconChoice("Midnight", name: nil)
                            iconChoice("Paper", name: "AppIconPaper")
                            iconChoice("Eclipse", name: "AppIconEclipse")
                        }
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)

                MXHairline()
                MXSectionHeader("Reading")

                VStack(alignment: .leading, spacing: MXSpace.m) {
                    Stepper(value: $bindableStore.readerFontOffset, in: -2...4) {
                        HStack {
                            Text("Reader text size")
                                .mxFont(.body)
                                .foregroundStyle(theme.text1)
                            Spacer()
                            Text(store.readerFontOffset == 0 ? "Default" : String(format: "%+d pt", store.readerFontOffset))
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                        }
                    }

                    pickerRow(title: "HTML mail", selection: $bindableStore.htmlDefaultRaw, options: HTMLDefaultChoice.allCases.map { ($0.rawValue, $0.title) })
                    pickerRow(title: "Load remote images", selection: $bindableStore.remoteImagePolicyRaw, options: RemoteImagePolicy.allCases.map { ($0.rawValue, $0.title) })
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)

                MXHairline()
                MXSectionHeader("Triage and compose")

                VStack(alignment: .leading, spacing: MXSpace.m) {
                    pickerRow(title: "After an action", selection: $bindableStore.afterActionRaw, options: AfterActionChoice.allCases.map { ($0.rawValue, $0.title) })

                    HStack {
                        Text("Undo send window")
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                        Spacer()
                        Picker("Undo send window", selection: $bindableStore.undoSendSeconds) {
                            Text("Off").tag(0)
                            Text("5 s").tag(5)
                            Text("10 s").tag(10)
                            Text("30 s").tag(30)
                        }
                        .tint(theme.signal)
                    }

                    Toggle("Haptics", isOn: $bindableStore.hapticsEnabled)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .tint(theme.signal)

                    swipeRows(.mail, layout: $bindableStore.mailSwipes)
                    swipeRows(.person, layout: $bindableStore.personSwipes)
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)

                MXHairline()
                SettingsNotificationsSection()

                MXHairline()
                SettingsServerSections()

                MXHairline()
                MXSectionHeader("Server")

                VStack(alignment: .leading, spacing: MXSpace.s) {
                    keyValueRow("Server", store.credentials?.serverURL ?? "Not connected")
                    keyValueRow("Phone", store.credentials?.deviceName ?? UIDevice.current.name)
                    keyValueRow("Workspace", store.credentials?.workspaceID ?? "Pending")
                    keyValueRow("Capabilities", (store.credentials?.capabilities ?? []).joined(separator: ", "))
                    keyValueRow("Event stream", store.isSSEConnected ? "Connected" : "Reconnecting")

                    MXDestructiveButton("Sign out of this server") {
                        showSignOutProof = true
                    }
                    .padding(.top, MXSpace.s)
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)

                MXHairline()
                MXSectionHeader("About")

                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.0.0"
                    let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
                    keyValueRow("Version", "\(version) (\(build))")
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)

                MXHairline()
                MXSectionHeader("System")

                VStack(alignment: .leading, spacing: 0) {
                    systemRow(.jobs, title: "Jobs", detail: "Long mail operations and their progress", route: .jobs, id: "jobs")
                    systemRow(.diagnostics, title: "Diagnostics", detail: "Server health, sync, logs and events", route: .diagnostics, id: "diagnostics")
                    systemRow(.invite, title: "Calendar", detail: "Connected calendar events, mail invites and detected dates", route: .invites, id: "invites")
                    systemRow(.recovery, title: "Recovery", detail: "Restore a profile from a backup", route: .recovery, id: "recovery")
                }
            }
            .padding(.bottom, 80)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle("Settings")
        .sheet(isPresented: $showSignOutProof) {
            MXProofSheet(
                title: "Sign out of this server?",
                explanation: "This removes cached mail and credentials from this phone and asks the server to forget this registration.",
                items: [
                    MXProofItem(id: "server", primary: store.credentials?.serverURL ?? "Server", secondary: "Deregister this phone"),
                    MXProofItem(id: "cache", primary: "Local SQLite cache", secondary: "Cleared from this device")
                ],
                applyTitle: "Sign out",
                onApply: {
                    showSignOutProof = false
                    Task { await store.signOut() }
                },
                onCancel: {
                    showSignOutProof = false
                }
            )
        }
    }

    private func systemRow(_ glyph: MXGlyph, title: String, detail: String, route: AppRoute, id: String) -> some View {
        NavigationLink(value: route) {
            HStack(spacing: MXSpace.m) {
                MXIcon(glyph, size: .row)
                    .foregroundStyle(theme.signal)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                    Text(detail)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                }
                Spacer(minLength: MXSpace.s)
                MXIcon(.chevronRight, size: .meta)
                    .foregroundStyle(theme.text3)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, MXSpace.pageX)
            .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .accessibilityIdentifier("settings.system.\(id)")
    }

    private func themeSwatch(_ id: MXThemeID) -> some View {
        let preview = id.theme
        let selected = store.themeModeRaw == id.rawValue
        return Button {
            MXHaptics.shared.screeningChoice()
            store.themeModeRaw = id.rawValue
        } label: {
            VStack(spacing: MXSpace.xs) {
                VStack(spacing: 0) {
                    preview.inkDesk.frame(height: 16)
                    preview.inkLamp.frame(height: 12)
                    HStack(spacing: 0) {
                        preview.text1
                        preview.signal
                    }
                    .frame(height: 16)
                }
                .frame(width: 52, height: 44)
                .clipShape(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                        .strokeBorder(selected ? theme.signal : theme.rule, lineWidth: selected ? 2 : 1)
                )

                Text(id.displayName)
                    .mxFont(.meta)
                    .foregroundStyle(selected ? theme.text1 : theme.text2)
            }
            .frame(maxWidth: .infinity)
        }
        .buttonStyle(.plain)
    }

    private func iconChoice(_ title: String, name: String?) -> some View {
        Button(title) {
            UIApplication.shared.setAlternateIconName(name)
        }
        .mxFont(.meta)
        .foregroundStyle(theme.signal)
        .padding(.horizontal, MXSpace.s)
        .padding(.vertical, 6)
        .overlay(
            RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                .strokeBorder(theme.rule, lineWidth: 1)
        )
    }

    private func swipeRows(_ list: SwipeList, layout: Binding<SwipeLayout>) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            Text("Swipes on \(list.title.lowercased())")
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
                .padding(.top, MXSpace.s)
            ForEach(SwipeSlot.allCases) { slot in
                pickerRow(
                    title: slot.title,
                    selection: Binding(
                        get: { layout.wrappedValue[slot].rawValue },
                        set: { layout.wrappedValue[slot] = SwipeVerb(rawValue: $0) ?? .none }
                    ),
                    options: list.verbs.map { ($0.rawValue, $0.title) }
                )
                .accessibilityIdentifier("settings.swipes.\(list.rawValue).\(slot.rawValue)")
            }
        }
    }

    private func pickerRow(title: String, selection: Binding<String>, options: [(String, String)]) -> some View {
        HStack {
            Text(title)
                .mxFont(.body)
                .foregroundStyle(theme.text1)
            Spacer()
            Picker(title, selection: selection) {
                ForEach(options, id: \.0) { value, label in
                    Text(label).tag(value)
                }
            }
            .tint(theme.signal)
        }
        .frame(minHeight: MXHit.min)
    }

    private func keyValueRow(_ key: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(key)
                .mxFont(.body)
                .foregroundStyle(theme.text2)
            Spacer()
            Text(value)
                .mxFont(.meta)
                .foregroundStyle(theme.text1)
                .multilineTextAlignment(.trailing)
        }
        .frame(minHeight: 34)
    }
}

public struct AccountsSettingsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var load: SettingsLoad<[MxrAccountDetail]> = .loading
    @State private var loadPermission: MxrPermissionRequired?
    @State private var canManage = true

    public init() {}

    public var body: some View {
        SettingsScaffold("Accounts") {
            switch load {
            case .loading:
                SettingsLoadingView(rows: 3)
            case .failed(let problem):
                if let loadPermission {
                    HomeCard {
                        PermissionNeededView(permission: loadPermission) { Task { await reload() } }
                            .padding(MXSpace.l)
                    }
                    .padding(.top, MXSpace.m)
                } else {
                    SettingsProblemView(problem: problem) { Task { await reload() } }
                }
            case .loaded(let accounts):
                if accounts.isEmpty {
                    MXEmptyState(
                        title: "No accounts yet.",
                        next: "Connect Gmail, Outlook or any IMAP mailbox to start syncing."
                    )
                } else {
                    HomeSectionTitle("Connected accounts")
                    HomeCard {
                        ForEach(Array(accounts.enumerated()), id: \.element.id) { index, account in
                            NavigationLink(value: AppRoute.accountDetail(accountID: account.account_id)) {
                                accountRow(account, showsDivider: index < accounts.count - 1)
                            }
                            .buttonStyle(.mxRow)
                            .accessibilityIdentifier("accounts.row.\(account.configKey)")
                        }
                    }
                }
                NavigationLink(value: AppRoute.addAccount) {
                    Label("Add account", systemImage: MXGlyph.add.systemName)
                }
                .buttonStyle(MXPrimaryButtonStyle(fullWidth: true))
                .disabled(store.isSampleMode)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.xl)
                .accessibilityIdentifier("accounts.add")
                if !canManage {
                    HomeSectionTitle("Changing accounts")
                    HomeCard {
                        PermissionNeededView(permission: store.permissionNeeded(MxrRemoteCapability.admin)) {
                            canManage = store.hasCapability(MxrRemoteCapability.admin)
                        }
                        .padding(MXSpace.l)
                    }
                    .accessibilityIdentifier("accounts.permission")
                    SettingsNote("This phone can see your accounts. Adding, signing in again, or changing an account needs Manage this computer.")
                }
            }
        }
        .refreshable { await reload() }
        .task { await reload() }
    }

    private func accountRow(_ account: MxrAccountDetail, showsDivider: Bool) -> some View {
        let freshness = store.freshness?.accounts.first { $0.account_id == account.account_id }
        let reading = AccountSyncHealth.reading(freshness, staleAfterSecs: store.freshness?.stale_after_secs ?? 900)
        let slot = account.identity?.color.map(MXAccountSlot.resolve) ?? store.accountSlot(for: account.account_id)
        let tag = account.identity?.tag ?? String(account.displayName.prefix(1)).uppercased()
        var facts = [account.providerTitle]
        if account.is_default { facts.insert("Default", at: 0) }
        return HStack(spacing: MXSpace.m) {
            MXAccountMark(tag: tag, slot: slot)
            VStack(alignment: .leading, spacing: 2) {
                Text(account.displayName)
                    .mxFont(.bodyStrong)
                    .foregroundStyle(account.enabled ? theme.text1 : theme.text2)
                Text(account.email)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text(facts.joined(separator: " · "))
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                if !account.enabled {
                    Text("Disabled")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                } else if let reading {
                    Text(reading.words)
                        .mxFont(.meta)
                        .foregroundStyle(reading.tone.color(in: theme))
                }
            }
            Spacer(minLength: MXSpace.s)
            MXIcon(.chevronRight, size: .meta)
                .foregroundStyle(theme.text3)
                .accessibilityHidden(true)
        }
        .padding(.horizontal, MXSpace.l)
        .padding(.vertical, MXSpace.m)
        .frame(maxWidth: .infinity, minHeight: 64, alignment: .leading)
        .contentShape(Rectangle())
        .overlay(alignment: .bottom) {
            if showsDivider {
                MXHairline().padding(.leading, MXSpace.l)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func reload() async {
        canManage = store.hasCapability(MxrRemoteCapability.admin)
        do {
            load = .loaded(try await store.reloadAccountDetails())
            loadPermission = nil
        } catch {
            if case .loaded = load { return }
            loadPermission = MxrPermissionRequired.from(error)
            load = .failed(SettingsProblem(error, doing: "load your accounts"))
        }
    }
}

struct SettingsNotificationsSection: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var scenePhase

    @State private var isRequesting = false
    @State private var isSendingTest = false
    @State private var note: String?

    var body: some View {
        @Bindable var notifications = MXNotificationManager.shared

        VStack(alignment: .leading, spacing: 0) {
            MXSectionHeader("Notifications")

            VStack(alignment: .leading, spacing: MXSpace.m) {
                HStack(alignment: .firstTextBaseline) {
                    Text("Status")
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                    Spacer()
                    Text(notifications.statusLabel)
                        .mxFont(.meta)
                        .foregroundStyle(notifications.authorizationStatus == .denied ? theme.danger : theme.text1)
                        .multilineTextAlignment(.trailing)
                }
                .frame(minHeight: 34)

                switch notifications.authorizationStatus {
                case .notDetermined:
                    Text("By default, mxr notifies you for people and to-dos. You can turn on other categories after enabling notifications.")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .fixedSize(horizontal: false, vertical: true)
                    MXPrimaryButton(isRequesting ? "Asking..." : "Enable notifications", fullWidth: true) {
                        Task { await enable() }
                    }
                    .disabled(isRequesting)
                case .denied:
                    Text("iOS is blocking notifications for mxr. Turn them on in iOS Settings.")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .fixedSize(horizontal: false, vertical: true)
                    MXSecondaryButton("Open iOS Settings", fullWidth: true) {
                        if let url = URL(string: UIApplication.openSettingsURLString) {
                            openURL(url)
                        }
                    }
                default:
                    if notifications.isAuthorized {
                        Text("By default, mxr notifies you for important mail, people, and to-dos. Turn on more categories below.")
                            .mxFont(.meta)
                            .foregroundStyle(theme.text3)
                            .fixedSize(horizontal: false, vertical: true)
                        toggleRow("Important mail", detail: "Urgent and high-stakes mail from any mode", isOn: $notifications.importantEnabled)
                        toggleRow("People and messages", detail: "Direct emails waiting on you", isOn: $notifications.peopleEnabled)
                        toggleRow("To-dos", detail: "Due, overdue, and reminder items", isOn: $notifications.todosEnabled)
                        toggleRow("Sign-in codes", detail: "One-time verification codes", isOn: $notifications.codesEnabled)
                        toggleRow("Updates", detail: "Services, receipts, builds, and parcels", isOn: $notifications.updatesEnabled)
                        toggleRow("Reading", detail: "Newsletters and subscriptions", isOn: $notifications.readingEnabled)
                        toggleRow("Other mail", detail: "Archive and screened mail", isOn: $notifications.otherMailEnabled)
                        if notifications.apnsDeviceToken == nil && notifications.lastRegistrationError == nil {
                            Text("Waiting for an Apple Push token from iOS. Background checks still run.")
                                .mxFont(.meta)
                                .foregroundStyle(theme.text3)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        if let error = notifications.lastRegistrationError {
                            Text("Push registration failed: \(error)")
                                .mxFont(.meta)
                                .foregroundStyle(theme.cue)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        if let error = notifications.lastPreferencesError {
                            Text("Could not sync notification settings: \(error)")
                                .mxFont(.meta)
                                .foregroundStyle(theme.cue)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        HStack(spacing: MXSpace.s) {
                            Button(isSendingTest ? "Sending..." : "Send test notification") {
                                Task { await sendTest() }
                            }
                            .buttonStyle(MXQuietButtonStyle(tone: .signal))
                            .disabled(isSendingTest)
                            .padding(.leading, -MXSpace.s)
                            Spacer()
                        }
                    }
                }

                if let note {
                    Text(note)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.m)
        }
        .task {
            await MXNotificationManager.shared.refreshStatus()
        }
        .onChange(of: scenePhase) { _, phase in
            guard phase == .active else { return }
            Task { await MXNotificationManager.shared.refreshStatus() }
        }
        .onChange(of: notifications.preferences) { _, _ in
            Task { await store.syncPushPreferences() }
        }
    }

    private func toggleRow(_ title: String, detail: String? = nil, isOn: Binding<Bool>) -> some View {
        Toggle(isOn: isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                if let detail {
                    Text(detail)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .tint(theme.signal)
        .frame(minHeight: MXHit.min)
    }

    private func enable() async {
        guard !isRequesting else { return }
        isRequesting = true
        defer { isRequesting = false }
        note = nil
        let granted = await MXNotificationManager.shared.requestAuthorization()
        if granted {
            await store.syncPushRegistration()
        } else {
            note = "Notifications stay off. You can turn them on later in iOS Settings."
        }
    }

    private func sendTest() async {
        guard !isSendingTest else { return }
        isSendingTest = true
        defer { isSendingTest = false }
        let sent = await MXNotificationManager.shared.sendTestNotification()
        note = sent ? "Test sent. It arrives in a moment." : "Could not send a test notification."
        if !sent { MXHaptics.shared.failure() }
    }
}
