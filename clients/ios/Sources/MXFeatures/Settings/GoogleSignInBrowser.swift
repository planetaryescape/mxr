import AuthenticationServices
import UIKit

@MainActor
final class GoogleSignInBrowser {
    static let callbackScheme = "mxr-signin"

    private var session: ASWebAuthenticationSession?
    private var anchor: WindowAnchor?
    private var onUserClosed: (@MainActor () -> Void)?
    private var generation = 0

    func open(_ url: URL, onUserClosed: @escaping @MainActor () -> Void) -> Bool {
        close()
        guard let window = Self.currentWindow() else { return false }
        let anchor = WindowAnchor(window: window)
        self.anchor = anchor
        self.onUserClosed = onUserClosed
        let opened = generation
        let session = ASWebAuthenticationSession(
            url: url,
            callback: .customScheme(Self.callbackScheme),
            completionHandler: Self.makeCompletionHandler(for: self, generation: opened)
        )
        session.presentationContextProvider = anchor
        session.prefersEphemeralWebBrowserSession = false
        self.session = session
        guard session.start() else {
            self.session = nil
            self.anchor = nil
            self.onUserClosed = nil
            generation += 1
            return false
        }
        return true
    }

    func close() {
        generation += 1
        session?.cancel()
        session = nil
        anchor = nil
        onUserClosed = nil
    }

    nonisolated static func makeCompletionHandler(
        for browser: GoogleSignInBrowser,
        generation opened: Int
    ) -> @Sendable (URL?, (any Error)?) -> Void {
        { [weak browser] _, _ in
            Task { @MainActor in
                browser?.handleSessionClosed(generation: opened)
            }
        }
    }

    private func handleSessionClosed(generation opened: Int) {
        guard generation == opened else { return }
        let callback = onUserClosed
        session = nil
        anchor = nil
        onUserClosed = nil
        callback?()
    }

    private static func currentWindow() -> UIWindow? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let scene = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        return scene?.windows.first(where: \.isKeyWindow) ?? scene?.windows.first
    }
}

@MainActor
private final class WindowAnchor: NSObject, ASWebAuthenticationPresentationContextProviding {
    private let window: UIWindow

    init(window: UIWindow) {
        self.window = window
    }

    nonisolated func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        MainActor.assumeIsolated { window }
    }
}
