import SwiftUI
import UIKit

@MainActor
@Observable
final class AccountSignInFlow {
    private(set) var session: MxrAuthSession?
    private(set) var problem: String?
    private(set) var isStarting = false
    private(set) var isFinishing = false
    private(set) var isFinished = false

    private var config: MxrAccountConfigInput?
    private var reauthorize = false
    private var pollTask: Task<Void, Never>?

    var isActive: Bool { session != nil || isStarting || problem != nil }

    func start(api: MxrAPIClient, config: MxrAccountConfigInput, reauthorize: Bool) async {
        stopPolling()
        self.config = config
        self.reauthorize = reauthorize
        session = nil
        problem = nil
        isFinished = false
        isStarting = true
        defer { isStarting = false }
        do {
            let started = try await api.startAuthSession(config, reauthorize: reauthorize)
            session = started
            poll(api: api)
        } catch {
            problem = SettingsProblem(error, doing: "start sign-in").message
        }
    }

    func restart(api: MxrAPIClient) async {
        guard let config else { return }
        await start(api: api, config: config, reauthorize: reauthorize)
    }

    func finish(api: MxrAPIClient) async -> Bool {
        guard let id = session?.session_id, session?.state == "authorized" else { return false }
        isFinishing = true
        defer { isFinishing = false }
        do {
            let completed = try await api.completeAuthSession(id: id)
            session = completed
            if completed.state == "failed" {
                problem = completed.error ?? "The account could not be saved."
                return false
            }
            isFinished = true
            stopPolling()
            return true
        } catch {
            problem = SettingsProblem(error, doing: "save the account").message
            return false
        }
    }

    func cancel(api: MxrAPIClient) async {
        stopPolling()
        if let id = session?.session_id, session?.isTerminal == false {
            try? await api.cancelAuthSession(id: id)
        }
        session = nil
        problem = nil
    }

    func stopPolling() {
        pollTask?.cancel()
        pollTask = nil
    }

    private func poll(api: MxrAPIClient) {
        pollTask?.cancel()
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self, let current = self.session, !current.isTerminal else { return }
                let seconds = max(Double(current.poll_interval_secs ?? 2), 1.5)
                try? await Task.sleep(for: .seconds(seconds))
                guard !Task.isCancelled else { return }
                do {
                    let next = try await api.fetchAuthSession(id: current.session_id)
                    guard !Task.isCancelled, self.session?.session_id == next.session_id else { return }
                    self.session = next
                } catch let error as MxrAPIError {
                    if case .unreachable = error { continue }
                    self.problem = SettingsProblem(error, doing: "check sign-in").message
                    return
                } catch {
                    return
                }
            }
        }
    }
}

struct AccountSignInPanel: View {
    @Environment(\.mxTheme) private var theme
    @Environment(\.openURL) private var openURL
    @Environment(AppStore.self) private var store

    let flow: AccountSignInFlow
    let provider: String
    let onFinished: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            if let session = flow.session {
                if let code = session.user_code, !session.isTerminal {
                    HStack(alignment: .center, spacing: MXSpace.m) {
                        Text(code)
                            .mxFont(.title, mono: true)
                            .foregroundStyle(theme.signal)
                            .textSelection(.enabled)
                            .accessibilityIdentifier("accounts.signin.code")
                        Spacer(minLength: 0)
                        Button {
                            UIPasteboard.general.string = code
                            MXHaptics.shared.codeCopied()
                            store.settingsToast("Code copied", glyph: .copy)
                        } label: {
                            Label("Copy", systemImage: MXGlyph.copy.systemName)
                        }
                        .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    }
                }
                Text(session.statusLine(provider: provider))
                    .mxFont(.body)
                    .foregroundStyle(statusColor(session))
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("accounts.signin.status")
                if let url = session.signInURL, !session.isTerminal {
                    MXSecondaryButton("Open \(provider) sign-in", glyph: .share, fullWidth: true) {
                        openURL(url)
                    }
                    .accessibilityIdentifier("accounts.signin.open")
                }
                if session.state == "authorized" && !flow.isFinished {
                    Button {
                        Task {
                            if await flow.finish(api: store.api) {
                                MXHaptics.shared.pairingApproved()
                                onFinished()
                            } else {
                                MXHaptics.shared.failure()
                            }
                        }
                    } label: {
                        HStack(spacing: MXSpace.s) {
                            if flow.isFinishing { ProgressView().tint(theme.onSignal) }
                            Text("Finish sign-in")
                        }
                    }
                    .buttonStyle(.mxPrimaryFullWidth)
                    .disabled(flow.isFinishing)
                    .accessibilityIdentifier("accounts.signin.finish")
                }
                if session.isTerminal && session.state != "authorized" {
                    MXSecondaryButton("Start over", glyph: .retry, fullWidth: true) {
                        Task { await flow.restart(api: store.api) }
                    }
                }
            } else if flow.isStarting {
                HStack(spacing: MXSpace.s) {
                    ProgressView().tint(theme.text3)
                    Text("Starting \(provider) sign-in.")
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                }
            }
            if let problem = flow.problem {
                Text(problem)
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
                    .fixedSize(horizontal: false, vertical: true)
                if flow.session == nil {
                    MXSecondaryButton("Try again", glyph: .retry, fullWidth: true) {
                        Task { await flow.restart(api: store.api) }
                    }
                }
            }
            if !flow.isFinished {
                Button("Cancel sign-in") {
                    Task { await flow.cancel(api: store.api) }
                }
                .buttonStyle(MXQuietButtonStyle(tone: .secondary))
                .accessibilityIdentifier("accounts.signin.cancel")
            }
        }
        .padding(MXSpace.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                .fill(theme.inkLamp)
        )
        .padding(.horizontal, MXSpace.pageX)
        .onDisappear { flow.stopPolling() }
    }

    private func statusColor(_ session: MxrAuthSession) -> Color {
        switch session.state {
        case "authorized": theme.ok
        case "failed", "cancelled": theme.danger
        default: theme.text2
        }
    }
}

struct WebFallbackCard: View {
    @Environment(\.mxTheme) private var theme
    @Environment(\.openURL) private var openURL
    @Environment(AppStore.self) private var store

    let title: String
    let explanation: String
    let webPath: String
    @State private var webURL: URL?
    @State private var checked = false

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            Text(title)
                .mxFont(.bodyStrong)
                .foregroundStyle(theme.text1)
            Text(explanation)
                .mxFont(.body)
                .foregroundStyle(theme.text2)
                .fixedSize(horizontal: false, vertical: true)
            if let webURL {
                MXSecondaryButton("Open mxr in Safari", glyph: .share, fullWidth: true) {
                    openURL(webURL)
                }
                .accessibilityIdentifier("settings.web.open")
            } else if checked {
                Text("Your server does not host the web app. Use mxr on your computer.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(MXSpace.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                .fill(theme.inkLamp)
        )
        .padding(.horizontal, MXSpace.pageX)
        .task { await resolveWebURL() }
    }

    private func resolveWebURL() async {
        defer { checked = true }
        guard !store.isSampleMode, let server = store.credentials?.serverURL,
              let base = try? MxrAPIClient.normalizeBaseURL(server) else { return }
        guard let ready = try? await store.api.fetchRemoteReady(), ready.web_enabled == true else { return }
        webURL = URL(string: webPath, relativeTo: base)?.absoluteURL
    }
}
