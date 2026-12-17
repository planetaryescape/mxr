import BackgroundTasks
import SwiftUI

@main
struct MxrApp: App {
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
                let client = MxrAPIClient(credentials: KeychainStore().load())
                _ = try? await client.fetchNow()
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
                }
                .onChange(of: store.hapticsEnabled) { _, enabled in
                    MXHaptics.shared.isEnabled = enabled
                }
        }
    }

    private func handleIncomingURL(_ url: URL) {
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
        default:
            break
        }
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
