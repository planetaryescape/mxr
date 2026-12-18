import AuthenticationServices
import UIKit

@MainActor
final class GoogleSignInBrowser {
    static let callbackScheme = "mxr-signin"

    private var session: ASWebAuthenticationSession?
    private var anchor: WindowAnchor?
    private var generation = 0

    func open(_ url: URL, onUserClosed: @escaping @MainActor () -> Void) -> Bool {
        close()
        guard let window = Self.currentWindow() else { return false }
        let anchor = WindowAnchor(window: window)
        self.anchor = anchor
        let opened = generation
        let session = ASWebAuthenticationSession(
            url: url,
            callback: .customScheme(Self.callbackScheme)
        ) { [weak self] _, _ in
            Task { @MainActor in
                guard let self, self.generation == opened else { return }
                self.session = nil
                self.anchor = nil
                onUserClosed()
            }
        }
        session.presentationContextProvider = anchor
        session.prefersEphemeralWebBrowserSession = false
        self.session = session
        guard session.start() else {
            self.session = nil
            self.anchor = nil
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
