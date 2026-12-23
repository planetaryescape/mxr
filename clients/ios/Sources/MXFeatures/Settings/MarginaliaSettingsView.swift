import SwiftUI

struct MarginaliaSettingsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var load: SettingsLoad<MxrMarginaliaStatus> = .loading
    @State private var url = ""
    @State private var token = ""
    @State private var isConnecting = false
    @State private var isSyncing = false
    @State private var confirmsDisconnect = false
    @State private var lastSync: MxrMarginaliaSync?

    var body: some View {
        SettingsScaffold("Marginalia") {
            SettingsNote("Open a newsletter item in Marginalia for its themes, margin notes and companion. The first time, mxr sends the item's text there. Highlights you make in Marginalia come back to the item here. Nothing is sent until you open one there.")
                .padding(.top, MXSpace.s)
            switch load {
            case .loading:
                SettingsLoadingView(rows: 2)
            case .failed(let problem):
                SettingsProblemView(problem: problem) { Task { await reload() } }
            case .loaded(let status):
                if status.connected {
                    connected(status)
                } else {
                    connectForm
                }
            }
        }
        .refreshable { await reload() }
        .task { await reload() }
        .confirmationDialog("Disconnect Marginalia?", isPresented: $confirmsDisconnect, titleVisibility: .visible) {
            Button("Disconnect", role: .destructive) {
                Task { await disconnect() }
            }
            .accessibilityIdentifier("settings.marginalia.disconnect.confirm")
        } message: {
            Text("mxr removes the token. Items already sent stay in Marginalia.")
        }
    }

    @ViewBuilder
    private func connected(_ status: MxrMarginaliaStatus) -> some View {
        HomeSectionTitle("Connected")
        HomeCard {
            SettingsRow(
                title: status.host ?? status.url ?? "Marginalia",
                detail: "\(status.sent) item\(status.sent == 1 ? "" : "s") sent",
                showsDivider: false
            ) {
                MXLiveDot(tone: .ok)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("settings.marginalia.status")
        }
        if let lastSync {
            SettingsNote(lastSync.summary)
            ForEach(Array(lastSync.failed.enumerated()), id: \.offset) { _, failure in
                SettingsNote("\(failure.item_key): \(failure.error)", tone: .danger)
            }
        }
        VStack(spacing: MXSpace.m) {
            Button {
                Task { await syncHighlights() }
            } label: {
                HStack(spacing: MXSpace.s) {
                    if isSyncing { ProgressView().tint(theme.text1) }
                    Text(isSyncing ? "Reading" : "Read highlights back")
                }
            }
            .buttonStyle(MXSecondaryButtonStyle(fullWidth: true))
            .disabled(isSyncing || isConnecting)
            .accessibilityIdentifier("settings.marginalia.sync")
            MXDestructiveButton("Disconnect", fullWidth: true) { confirmsDisconnect = true }
                .disabled(isSyncing || isConnecting)
                .accessibilityIdentifier("settings.marginalia.disconnect")
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.m)
        SettingsNote("Disconnecting removes the token. Items already sent stay in Marginalia.")
    }

    private var connectForm: some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            SettingsTextField(label: "Marginalia address", placeholder: "https://reader.example.com", text: $url, keyboard: .URL, contentType: .URL, identifier: "settings.marginalia.url")
            SettingsTextField(label: "Token", placeholder: "mrg_...", text: $token, secure: true, identifier: "settings.marginalia.token")
            Text("Create a token in Marginalia under Account, Connected apps. mxr checks it with Marginalia, then keeps it in its secrets file.")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .fixedSize(horizontal: false, vertical: true)
            Button {
                Task { await connect() }
            } label: {
                HStack(spacing: MXSpace.s) {
                    if isConnecting { ProgressView().tint(theme.onSignal) }
                    Text(isConnecting ? "Checking" : "Connect")
                }
            }
            .buttonStyle(.mxPrimaryFullWidth)
            .disabled(isConnecting || url.trimmingCharacters(in: .whitespaces).isEmpty || token.trimmingCharacters(in: .whitespaces).isEmpty)
            .accessibilityIdentifier("settings.marginalia.connect")
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.l)
    }

    private func reload() async {
        if store.isSampleMode {
            load = .loaded(SampleSettingsProvider.marginalia())
            return
        }
        if load.value == nil { load = .loading }
        do {
            load = .loaded(try await store.api.fetchMarginaliaStatus())
        } catch {
            load = .failed(SettingsProblem(error, doing: "load Marginalia"))
        }
    }

    private func connect() async {
        isConnecting = true
        defer { isConnecting = false }
        let address = url.trimmingCharacters(in: .whitespaces)
        let secret = token.trimmingCharacters(in: .whitespaces)
        var status: MxrMarginaliaStatus?
        let saved = await store.settingsChange(doing: "connect Marginalia", success: "Marginalia connected") {
            status = try await store.api.setMarginaliaConnection(url: address, token: secret)
        }
        if saved, let status {
            token = ""
            load = .loaded(status)
        }
    }

    private func disconnect() async {
        isConnecting = true
        defer { isConnecting = false }
        var status: MxrMarginaliaStatus?
        let saved = await store.settingsChange(doing: "disconnect Marginalia", success: "Marginalia disconnected") {
            status = try await store.api.setMarginaliaConnection(url: nil, token: nil)
        }
        if saved, let status {
            lastSync = nil
            load = .loaded(status)
        }
    }

    private func syncHighlights() async {
        isSyncing = true
        defer { isSyncing = false }
        var result: MxrMarginaliaSync?
        let saved = await store.settingsChange(doing: "read highlights back") {
            result = try await store.api.syncMarginaliaHighlights()
        }
        if saved, let result {
            lastSync = result
            store.settingsToast(result.summary)
            await reload()
        }
    }
}
