import SwiftUI
import UIKit

@MainActor
@Observable
final class AccountSignInFlow {
    private(set) var session: MxrAuthSession?
    private(set) var problem: String?
    private(set) var permission: MxrPermissionRequired?
    private(set) var isStarting = false
    private(set) var isFinishing = false
    private(set) var isFinished = false
    private(set) var usesInAppBrowser = false
    private(set) var finishedOnItsOwn = false

    private var config: MxrAccountConfigInput?
    private var reauthorize = false
    private var pollTask: Task<Void, Never>?
    private var listener: LoopbackRedirectListener?
    private var redirectTask: Task<Void, Never>?
    private let browser = GoogleSignInBrowser()
    private static let googleWindow: TimeInterval = 600

    var isActive: Bool { session != nil || isStarting || problem != nil || permission != nil }

    func start(api: MxrAPIClient, config: MxrAccountConfigInput, reauthorize: Bool) async {
        stopPolling()
        tearDownGoogle()
        self.config = config
        self.reauthorize = reauthorize
        session = nil
        problem = nil
        permission = nil
        isFinished = false
        finishedOnItsOwn = false
        usesInAppBrowser = config.isGmail
        isStarting = true
        defer { isStarting = false }
        if config.isGmail {
            await startGoogle(api: api, config: config, reauthorize: reauthorize)
            return
        }
        do {
            let started = try await api.startAuthSession(config, reauthorize: reauthorize)
            session = started
            poll(api: api)
        } catch {
            fail(error)
        }
    }

    func restart(api: MxrAPIClient) async {
        guard let config else { return }
        await start(api: api, config: config, reauthorize: reauthorize)
    }

    func finish(api: MxrAPIClient) async -> Bool {
        guard let id = session?.session_id, session?.state == "authorized" else { return false }
        isFinishing = true
        permission = nil
        problem = nil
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
            permission = MxrPermissionRequired.from(error)
            problem = SettingsProblem(error, doing: "save the account").message
            return false
        }
    }

    func cancel(api: MxrAPIClient) async {
        stopPolling()
        tearDownGoogle()
        if let id = session?.session_id, session?.isTerminal == false {
            try? await api.cancelAuthSession(id: id)
        }
        session = nil
        problem = nil
        permission = nil
    }

    func stopPolling() {
        pollTask?.cancel()
        pollTask = nil
    }

    private func fail(_ error: Error) {
        if let needed = MxrPermissionRequired.from(error) {
            permission = needed
        } else {
            problem = Self.startProblem(error)
        }
    }

    private static func startProblem(_ error: Error) -> String {
        if case MxrAPIError.serverError(_, _, let message) = error, message.contains("runs only on the host") {
            return "Your computer does not let a paired phone sign in to mail accounts. Do it in mxr on that computer, or connect this phone with the computer's host token."
        }
        return SettingsProblem(error, doing: "start sign-in").message
    }

    private func startGoogle(api: MxrAPIClient, config: MxrAccountConfigInput, reauthorize: Bool) async {
        let listener = LoopbackRedirectListener()
        self.listener = listener
        let port: UInt16
        do {
            port = try await listener.start()
        } catch {
            guard self.listener === listener else { return }
            self.listener = nil
            problem = "This phone could not get ready for Google sign-in. Try again."
            return
        }
        let started: MxrAuthSession
        do {
            started = try await api.startGmailLoopbackSession(config, reauthorize: reauthorize, redirectPort: port)
        } catch {
            listener.stop()
            guard self.listener === listener else { return }
            self.listener = nil
            fail(error)
            return
        }
        guard self.listener === listener else {
            listener.stop()
            try? await api.cancelAuthSession(id: started.session_id)
            return
        }
        session = started
        if started.state == "authorized" || started.isTerminal {
            listener.stop()
            self.listener = nil
            return
        }
        guard let url = started.auth_url.flatMap(URL.init(string:)),
              let expectedState = LoopbackRedirect.expectedState(authURL: url, port: port) else {
            await abandonGoogle(api: api, sessionID: started.session_id, problem: "Update mxr on your computer to sign in to Gmail from this phone.")
            return
        }
        let opened = browser.open(url) { [weak self] in
            guard let self, self.listener === listener else { return }
            Task { await self.abandonGoogle(api: api, sessionID: started.session_id, problem: "Sign-in was cancelled.") }
        }
        guard opened else {
            await abandonGoogle(api: api, sessionID: started.session_id, problem: "Could not open Google sign-in. Try again.")
            return
        }
        redirectTask = Task { [weak self] in
            let result: Result<LoopbackRedirect.Outcome, Error>
            do {
                result = .success(try await listener.waitForRedirect(expectedState: expectedState, timeout: Self.googleWindow))
            } catch {
                result = .failure(error)
            }
            await self?.handleRedirect(result, from: listener, api: api, sessionID: started.session_id)
        }
    }

    private func handleRedirect(
        _ result: Result<LoopbackRedirect.Outcome, Error>,
        from listener: LoopbackRedirectListener,
        api: MxrAPIClient,
        sessionID: String
    ) async {
        guard self.listener === listener else { return }
        switch result {
        case .success(.code(let code, let state)):
            self.listener = nil
            redirectTask = nil
            browser.close()
            isFinishing = true
            defer { isFinishing = false }
            do {
                let done = try await api.completeAuthSession(id: sessionID, code: code, state: state)
                session = done
                if done.state == "authorized" {
                    isFinished = true
                    finishedOnItsOwn = true
                }
            } catch {
                permission = MxrPermissionRequired.from(error)
                problem = SettingsProblem(error, doing: "finish sign-in").message
                if let latest = try? await api.fetchAuthSession(id: sessionID) {
                    session = latest
                }
            }
        case .success(.denied(let reason)):
            let text = reason == "access_denied"
                ? "Google sign-in was not allowed. Try again when you are ready."
                : "Google stopped the sign-in (\(reason)). Try again."
            await abandonGoogle(api: api, sessionID: sessionID, problem: text)
        case .failure(LoopbackRedirectError.timedOut):
            await abandonGoogle(api: api, sessionID: sessionID, problem: "Google sign-in took too long. Try again.")
        case .failure(LoopbackRedirectError.stopped), .failure(is CancellationError):
            return
        case .failure:
            await abandonGoogle(api: api, sessionID: sessionID, problem: "This phone stopped waiting for Google. Try again.")
        }
    }

    private func abandonGoogle(api: MxrAPIClient, sessionID: String, problem text: String) async {
        tearDownGoogle()
        session = nil
        problem = text
        try? await api.cancelAuthSession(id: sessionID)
    }

    private func tearDownGoogle() {
        redirectTask?.cancel()
        redirectTask = nil
        listener?.stop()
        listener = nil
        browser.close()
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
                if let url = session.signInURL, !session.isTerminal, !flow.usesInAppBrowser {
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
                if flow.usesInAppBrowser && flow.isFinishing {
                    HStack(spacing: MXSpace.s) {
                        ProgressView().tint(theme.text3)
                        Text("Saving your Gmail account.")
                            .mxFont(.body)
                            .foregroundStyle(theme.text2)
                    }
                    .accessibilityIdentifier("accounts.signin.saving")
                }
            } else if flow.isStarting {
                HStack(spacing: MXSpace.s) {
                    ProgressView().tint(theme.text3)
                    Text("Starting \(provider) sign-in.")
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                }
            }
            if let permission = flow.permission {
                PermissionNeededView(permission: permission) {
                    Task {
                        if flow.session?.state == "authorized", await flow.finish(api: store.api) {
                            MXHaptics.shared.pairingApproved()
                            onFinished()
                        } else if flow.session == nil {
                            await flow.restart(api: store.api)
                        }
                    }
                }
            } else if let problem = flow.problem {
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
        .onChange(of: flow.finishedOnItsOwn) { _, finished in
            guard finished else { return }
            MXHaptics.shared.pairingApproved()
            onFinished()
        }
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
