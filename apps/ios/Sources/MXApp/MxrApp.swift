import BackgroundTasks
import SwiftUI

@main
struct MxrApp: App {
    @UIApplicationDelegateAdaptor(MxrAppDelegate.self) private var appDelegate
    @State private var store = AppStore()
    @Environment(\.scenePhase) private var scenePhase

    init() {
        MXFontFactory.registerBundledFont()
        BGTaskScheduler.shared.register(
            forTaskWithIdentifier: "xyz.planetaryescape.Mxr.refresh",
            using: nil
        ) { task in
            guard let refreshTask = task as? BGAppRefreshTask else {
                task.setTaskCompleted(success: false)
                return
            }
            Task { @MainActor in
                if let creds = KeychainStore().load(), !creds.isSampleMode {
                    let client = MxrAPIClient(credentials: creds)
                    async let nowTask = try? client.fetchNow()
                    async let codesTask = (try? client.fetchCodes()) ?? []
                    if let now = await nowTask {
                        let codes = await codesTask
                        await MXNotificationManager.shared.processBackgroundNow(now, codes: codes)
                    }
                }
                refreshTask.setTaskCompleted(success: true)
            }
        }
    }

    var body: some Scene {
        WindowGroup {
            RootContainerView()
                .environment(store)
                .mxThemeRoot(
                    mode: store.themeMode,
                    darkChoice: store.systemDarkTheme,
                    lightChoice: store.systemLightTheme,
                    density: store.density,
                    readerFontOffset: store.readerFontOffset
                )
                .onOpenURL { url in
                    handleIncomingURL(url)
                }
                .onChange(of: scenePhase) { _, phase in
                    store.handleScenePhase(phase)
                    if phase == .background {
                        scheduleBackgroundRefresh()
                    }
                }
                .onAppear {
                    MXHaptics.shared.isEnabled = store.hapticsEnabled
                    MXNotificationManager.shared.onOpenDeepLink = { url in
                        handleIncomingURL(url)
                    }
                    Task {
                        if store.isConnected && !store.isSampleMode {
                            _ = await MXNotificationManager.shared.requestAuthorizationIfNotDetermined()
                        } else {
                            await MXNotificationManager.shared.refreshStatus()
                        }
                        await store.syncPushRegistration()
                    }
                }
                .onChange(of: store.isConnected) { _, connected in
                    guard connected else { return }
                    if let pendingShareID = store.pendingShareID {
                        store.pendingShareID = nil
                        openSharedCompose(id: pendingShareID)
                    }
                    if !store.isSampleMode {
                        Task {
                            _ = await MXNotificationManager.shared.requestAuthorizationIfNotDetermined()
                            await store.syncPushRegistration()
                        }
                    }
                }
                .onChange(of: store.hapticsEnabled) { _, enabled in
                    MXHaptics.shared.isEnabled = enabled
                }
                .onChange(of: MXNotificationManager.shared.apnsDeviceToken) { _, _ in
                    Task { await store.syncPushRegistration() }
                }
        }
    }

    private func handleIncomingURL(_ url: URL) {
        if url.scheme?.lowercased() == "mxr", url.host?.lowercased() == "share" {
            let shareID = url.path.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            guard !shareID.isEmpty else { return }
            if store.isConnected {
                openSharedCompose(id: shareID)
            } else {
                store.pendingShareID = shareID
            }
            return
        }
        guard store.isConnected else { return }
        if url.scheme?.lowercased() == "mailto" {
            let raw = url.absoluteString.replacingOccurrences(of: "mailto:", with: "", options: [.caseInsensitive, .anchored])
            let parts = raw.split(separator: "?", maxSplits: 1)
            let recipient = String(parts.first ?? "").removingPercentEncoding
            var subject: String?
            var body: String?
            if let comp = URLComponents(url: url, resolvingAgainstBaseURL: false) {
                subject = comp.queryItems?.first(where: { $0.name.lowercased() == "subject" })?.value
                body = comp.queryItems?.first(where: { $0.name.lowercased() == "body" })?.value
            }
            store.activeCompose = ComposeTrigger(
                kind: "new",
                initialTo: recipient,
                initialSubject: subject,
                initialBody: body
            )
            return
        }
        guard url.scheme?.lowercased() == "mxr" else { return }
        switch url.host?.lowercased() {
        case "compose":
            store.activeCompose = ComposeTrigger(kind: "new")
        case "now":
            store.selectedTab = .now
        case "messages":
            store.selectedTab = .messages
        case "todos", "todo":
            store.selectedTab = .todo
        case "reading":
            store.selectedTab = .reading
        case "search":
            store.showSearchSheet = true
        case "thread":
            let threadID = url.path.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            if !threadID.isEmpty {
                store.selectedTab = .now
                store.pendingDeepLinkRoute = .thread(threadID: threadID, listThreadIDs: [threadID], index: 0)
            }
        default:
            break
        }
    }

    private func openSharedCompose(id shareID: String) {
        guard let payload = MXSharedCompose.load(id: shareID) else {
            store.showToast(UndoToastState(message: "Could not open the shared item.", glyphName: "exclamationmark.triangle", canUndo: false))
            return
        }
        store.showSearchSheet = false
        store.showSyncSheet = false
        store.activeCompose = ComposeTrigger(
            kind: "new",
            initialSubject: payload.subject,
            initialBody: payload.body,
            initialAttachments: payload.attachments,
            initialWarnings: payload.warnings,
            sharedPayloadID: payload.id
        )
    }

    private func scheduleBackgroundRefresh() {
        guard store.isConnected && !store.isSampleMode else { return }
        let request = BGAppRefreshTaskRequest(identifier: "xyz.planetaryescape.Mxr.refresh")
        request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
        try? BGTaskScheduler.shared.submit(request)
    }
}

struct RootContainerView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    var body: some View {
        Group {
            if store.isConnected {
                MainShellView()
            } else {
                OnboardingConnectView()
            }
        }
        .id(theme.id)
        .background(theme.inkDesk.ignoresSafeArea())
        .mxSystemChrome()
    }
}
