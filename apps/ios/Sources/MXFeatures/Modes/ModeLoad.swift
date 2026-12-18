import SwiftUI

enum ModeLoad<Value> {
    case loading
    case loaded(Value)
    case failed(ModeLoadError)

    var value: Value? {
        if case .loaded(let value) = self { return value }
        return nil
    }

    var error: ModeLoadError? {
        if case .failed(let error) = self { return error }
        return nil
    }

    var isLoading: Bool {
        if case .loading = self { return true }
        return false
    }
}

struct ModeLoadError: Error, Equatable {
    enum Kind: Equatable {
        case offline
        case hostOnly
        case needsGrant
        case server
    }

    let kind: Kind
    let detail: String
    let permission: MxrPermissionRequired?

    init(kind: Kind, detail: String, permission: MxrPermissionRequired? = nil) {
        self.kind = kind
        self.detail = detail
        self.permission = permission
    }

    init(_ error: Error, isOffline: Bool) {
        if let api = error as? MxrAPIError {
            let message = api.errorDescription ?? String(describing: api)
            switch api {
            case .unreachable:
                self.init(kind: .offline, detail: message)
            case .serverError(_, _, let text) where text.contains("runs only on the host"):
                self.init(kind: .hostOnly, detail: text)
            case .permissionRequired(let permission):
                self.init(kind: .needsGrant, detail: permission.message, permission: permission)
            case .serverError(_, _, let text) where text.contains("host-approved grant"):
                self.init(kind: .needsGrant, detail: text, permission: MxrPermissionRequired.fromMessage(text))
            default:
                self.init(kind: isOffline ? .offline : .server, detail: message)
            }
            return
        }
        self.init(kind: isOffline ? .offline : .server, detail: error.localizedDescription)
    }

    func title(for place: String) -> String {
        switch kind {
        case .offline: "\(place) needs a connection."
        case .hostOnly: "\(place) opens only on the computer that runs mxr."
        case .needsGrant: "This phone does not have permission."
        case .server: "Could not load \(place)."
        }
    }

    var stillWorks: String {
        switch kind {
        case .offline: "Your mail on this phone still works. Try again when you are back online."
        case .hostOnly: "Open mxr on that computer to see it. Mail on this phone still works."
        case .needsGrant: "Grant \(MxrRemoteCapability.plainName(permission?.capability ?? MxrRemoteCapability.triage)) on your computer, then check again."
        case .server: "The rest of mxr still works."
        }
    }

    var canRetry: Bool { kind != .hostOnly }
}

struct ModeLoadFailureView: View {
    let place: String
    let error: ModeLoadError
    let retry: () -> Void

    var body: some View {
        if error.kind == .needsGrant {
            PermissionNeededView(
                permission: error.permission ?? MxrPermissionRequired(
                    capability: MxrRemoteCapability.triage,
                    grantCommand: nil,
                    message: error.detail
                ),
                onGranted: retry
            )
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.xl)
        } else {
            failure
        }
    }

    private var failure: some View {
        MXErrorState(
            title: error.title(for: place),
            stillWorks: error.stillWorks,
            fixTitle: error.canRetry ? "Try again" : nil,
            onFix: error.canRetry ? retry : nil,
            details: error.detail
        )
    }
}

@MainActor
enum ModeFeedback {
    static func failed(_ store: AppStore, _ message: String) {
        MXHaptics.shared.failure()
        store.showToast(UndoToastState(message: message, glyphName: MXGlyph.warning.systemName, canUndo: false))
    }

    static func failed(_ store: AppStore, _ error: Error, _ message: String) {
        if store.askForPermission(ifNeededBy: error) { return }
        failed(store, message)
    }

    static func done(_ store: AppStore, _ message: String, glyph: MXGlyph, undo: (@MainActor @Sendable () async -> Void)? = nil) {
        store.showToast(UndoToastState(message: message, glyphName: glyph.systemName, canUndo: undo != nil, onUndo: undo))
    }

    static func openSearch(_ store: AppStore, query: String) {
        store.pendingSearchQuery = query
        store.showSearchSheet = true
    }

    nonisolated static func searchValue(_ value: String) -> String {
        guard value.contains(where: \.isWhitespace) else { return value }
        return "\"\(value.replacingOccurrences(of: "\"", with: ""))\""
    }
}

enum ModeCount {
    static func plural(_ count: Int, _ one: String, _ many: String? = nil) -> String {
        "\(count) \(count == 1 ? one : (many ?? one + "s"))"
    }

    static func plural(_ count: Int64, _ one: String, _ many: String? = nil) -> String {
        plural(Int(count), one, many)
    }

    static func duration(_ seconds: Double?) -> String {
        guard let seconds, seconds.isFinite, seconds >= 0 else { return "n/a" }
        if seconds < 60 { return "\(Int(seconds.rounded()))s" }
        if seconds < 3600 { return "\(Int((seconds / 60).rounded()))m" }
        if seconds < 86_400 { return trimmed(seconds / 3600) + "h" }
        return trimmed(seconds / 86_400) + "d"
    }

    static func shortDuration(_ seconds: Int64) -> String {
        let s = max(0, seconds)
        if s < 3600 { return "\(max(1, s / 60))m" }
        if s < 86_400 { return "\(s / 3600)h" }
        if s < 14 * 86_400 { return "\(s / 86_400)d" }
        return "\(s / (7 * 86_400))w"
    }

    static func days(_ value: Double) -> String {
        trimmed(value) + "d"
    }

    static func bytes(_ value: Int64) -> String {
        ByteCountFormatter.string(fromByteCount: value, countStyle: .file)
    }

    private static func trimmed(_ value: Double) -> String {
        let rounded = (value * 10).rounded() / 10
        return rounded.rounded() == rounded ? String(Int(rounded)) : String(format: "%.1f", rounded)
    }
}

@MainActor
@Observable
final class ModeHiddenRows {
    private(set) var ids: Set<String> = []

    func hide(_ id: String) {
        ids.insert(id)
    }

    func show(_ id: String) {
        ids.remove(id)
    }

    func reset() {
        ids.removeAll()
    }

    func contains(_ id: String) -> Bool {
        ids.contains(id)
    }
}
