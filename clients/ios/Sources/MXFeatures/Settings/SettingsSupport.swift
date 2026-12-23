import SwiftUI

public enum SettingsSectionID: String, CaseIterable, Hashable, Sendable {
    case compose
    case snippets
    case languageModel
    case voice
    case sound
    case marginalia
    case devices

    var title: String {
        switch self {
        case .compose: "Compose and signatures"
        case .snippets: "Snippets"
        case .languageModel: "Language model"
        case .voice: "Voice"
        case .sound: "Sound"
        case .marginalia: "Marginalia"
        case .devices: "Devices and access keys"
        }
    }

    var detail: String {
        switch self {
        case .compose: "Draft with, default account and signatures."
        case .snippets: "Reusable text, expanded in compose with ;name."
        case .languageModel: "Models and routes behind summaries and drafts."
        case .voice: "How you write, learned from sent mail."
        case .sound: "Soft tones for send, archive and snooze."
        case .marginalia: "The reading app newsletter items open in."
        case .devices: "Computers, phones and keys that reach your mail."
        }
    }

    var glyph: MXGlyph {
        switch self {
        case .compose: .compose
        case .snippets: .code
        case .languageModel: .tune
        case .voice: .voice
        case .sound: .sound
        case .marginalia: .reading
        case .devices: .devices
        }
    }
}

enum SettingsLoad<Value> {
    case loading
    case loaded(Value)
    case failed(SettingsProblem)

    var value: Value? {
        if case .loaded(let value) = self { return value }
        return nil
    }
}

struct SettingsProblem: Error, Equatable {
    let title: String
    let detail: String
    let raw: String?

    init(title: String, detail: String, raw: String? = nil) {
        self.title = title
        self.detail = detail
        self.raw = raw
    }

    init(_ error: Error, doing action: String) {
        if let problem = error as? SettingsProblem {
            self = problem
        } else if let api = error as? MxrAPIError {
            switch api {
            case .unreachable:
                self.init(title: "You are offline.", detail: "Could not reach your server to \(action). Check your connection, then try again.")
            case .unauthorized(let message):
                self.init(title: "Your server did not accept this phone.", detail: "Sign in again from Settings.", raw: message)
            case .permissionRequired(let permission):
                self.init(title: "This phone does not have permission.", detail: "Grant \(permission.plainName) on your computer: \(permission.command(clientID: nil))", raw: permission.message)
            case .serverError(let status, _, let message) where status == 403:
                self.init(title: "This phone cannot \(action).", detail: "Your server keeps this to computers you sign in to.", raw: message)
            case .serverError(let status, _, let message) where status == 404:
                self.init(title: "Your server does not offer this yet.", detail: "Update mxr on your computer, then try again.", raw: message)
            default:
                self.init(title: "Could not \(action).", detail: api.localizedDescription)
            }
        } else {
            self.init(title: "Could not \(action).", detail: error.localizedDescription)
        }
    }

    var message: String {
        "\(title) \(detail)"
    }
}

extension AppStore {
    func reloadAccountDetails() async throws -> [MxrAccountDetail] {
        if isSampleMode { return SampleSettingsProvider.accounts() }
        let details = try await api.fetchAccountDetails()
        if let summaries = try? await api.fetchAccounts() {
            accounts = summaries
        }
        if let latest = try? await api.fetchFreshness() {
            freshness = latest
        }
        return details
    }

    func settingsToast(_ message: String, glyph: MXGlyph = .check) {
        showToast(UndoToastState(message: message, glyphName: glyph.systemName, canUndo: false))
    }

    @discardableResult
    func settingsChange(
        doing action: String,
        success: String? = nil,
        onPermission: (@MainActor (MxrPermissionRequired) -> Void)? = nil,
        _ work: () async throws -> Void
    ) async -> Bool {
        guard !isSampleMode else {
            settingsToast("Sample data cannot be changed. Connect your server first.", glyph: .warning)
            return false
        }
        do {
            try await work()
            if let success { settingsToast(success) }
            return true
        } catch {
            if let needed = MxrPermissionRequired.from(error), let onPermission {
                MXHaptics.shared.failure()
                onPermission(needed)
                return false
            }
            if askForPermission(ifNeededBy: error) { return false }
            MXHaptics.shared.failure()
            settingsToast(SettingsProblem(error, doing: action).message, glyph: .warning)
            return false
        }
    }
}

struct SettingsTextEditorSheet: View {
    struct Draft: Equatable {
        var name: String
        var body: String
    }

    let title: String
    let nameLabel: String
    let namePlaceholder: String
    let bodyLabel: String
    let bodyPlaceholder: String
    let note: String?
    let isRenamable: Bool
    let identifier: String
    let validate: (Draft) -> String?
    let save: @MainActor (Draft, @escaping @MainActor (MxrPermissionRequired) -> Void) async -> Bool

    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    @State private var draft: Draft
    @State private var isSaving = false
    @State private var permission: MxrPermissionRequired?

    init(
        title: String,
        nameLabel: String,
        namePlaceholder: String,
        bodyLabel: String,
        bodyPlaceholder: String,
        note: String? = nil,
        initial: Draft,
        isRenamable: Bool,
        identifier: String,
        validate: @escaping (Draft) -> String?,
        save: @escaping @MainActor (Draft, @escaping @MainActor (MxrPermissionRequired) -> Void) async -> Bool
    ) {
        self.title = title
        self.nameLabel = nameLabel
        self.namePlaceholder = namePlaceholder
        self.bodyLabel = bodyLabel
        self.bodyPlaceholder = bodyPlaceholder
        self.note = note
        self.isRenamable = isRenamable
        self.identifier = identifier
        self.validate = validate
        self.save = save
        _draft = State(initialValue: initial)
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.l) {
                    if isRenamable {
                        SettingsTextField(label: nameLabel, placeholder: namePlaceholder, text: $draft.name, identifier: "\(identifier).name")
                    } else {
                        VStack(alignment: .leading, spacing: MXSpace.xs) {
                            Text(nameLabel.uppercased())
                                .mxFont(.eyebrow)
                                .foregroundStyle(theme.text3)
                            Text(draft.name)
                                .mxFont(.bodyStrong)
                                .foregroundStyle(theme.text1)
                        }
                    }
                    SettingsTextArea(label: bodyLabel, placeholder: bodyPlaceholder, text: $draft.body, identifier: "\(identifier).body")
                    if let note {
                        Text(note)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text3)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let problem = validate(draft), !(draft.name.isEmpty && draft.body.isEmpty) {
                        Text(problem)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(MXSpace.pageX)
            }
            .background(theme.inkDesk.ignoresSafeArea())
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(theme.text2)
                        .disabled(isSaving)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button {
                        Task {
                            isSaving = true
                            let saved = await save(draft) { permission = $0 }
                            isSaving = false
                            if saved { dismiss() }
                        }
                    } label: {
                        if isSaving { ProgressView() } else { Text("Save") }
                    }
                    .foregroundStyle(theme.signal)
                    .disabled(validate(draft) != nil || isSaving)
                    .accessibilityIdentifier("\(identifier).save")
                }
            }
        }
        .presentationDetents([.large])
        .interactiveDismissDisabled(isSaving)
        .permissionSheet($permission)
    }
}

struct SettingsScaffold<Content: View>: View {
    @Environment(\.mxTheme) private var theme
    @Environment(AppStore.self) private var store
    private let title: String
    private let content: Content

    init(_ title: String, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if store.isSampleMode {
                    SettingsNote("Sample data. Connect your server to change these settings.")
                        .padding(.top, MXSpace.s)
                }
                content
            }
            .padding(.bottom, 80)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle(title)
        .mxOfflineBanner(store.isOffline ? store.offlineBannerMessage : nil)
    }
}

struct SettingsLoadingView: View {
    var rows: Int = 4

    var body: some View {
        MXSkeletonList(isLoading: true, rowCount: rows, hasLead: false) { EmptyView() }
            .padding(.top, MXSpace.m)
    }
}

struct SettingsProblemView: View {
    let problem: SettingsProblem
    let retry: () -> Void

    var body: some View {
        MXErrorState(
            title: problem.title,
            stillWorks: problem.detail,
            fixTitle: "Try again",
            onFix: retry,
            details: problem.raw
        )
    }
}

struct SettingsNote: View {
    @Environment(\.mxTheme) private var theme
    private let text: String
    private let tone: MXTone

    init(_ text: String, tone: MXTone = .faint) {
        self.text = text
        self.tone = tone
    }

    var body: some View {
        Text(text)
            .mxFont(.meta)
            .foregroundStyle(tone.color(in: theme))
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.xs)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct SettingsRow<Trailing: View>: View {
    @Environment(\.mxTheme) private var theme
    let title: String
    var detail: String?
    var showsDivider: Bool = true
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        HStack(alignment: .center, spacing: MXSpace.m) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                if let detail, !detail.isEmpty {
                    Text(detail)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: MXSpace.s)
            trailing()
        }
        .padding(.horizontal, MXSpace.l)
        .padding(.vertical, MXSpace.m)
        .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
        .overlay(alignment: .bottom) {
            if showsDivider {
                MXHairline().padding(.leading, MXSpace.l)
            }
        }
    }
}

extension SettingsRow where Trailing == EmptyView {
    init(title: String, detail: String? = nil, showsDivider: Bool = true) {
        self.title = title
        self.detail = detail
        self.showsDivider = showsDivider
        self.trailing = { EmptyView() }
    }
}

struct SettingsLinkRow: View {
    @Environment(\.mxTheme) private var theme
    let glyph: MXGlyph?
    let title: String
    var detail: String?
    var trailingText: String?
    var showsDivider: Bool = true

    var body: some View {
        HStack(spacing: MXSpace.m) {
            if let glyph {
                MXIcon(glyph, size: .row)
                    .foregroundStyle(theme.signal)
                    .frame(width: 28)
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                if let detail, !detail.isEmpty {
                    Text(detail)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .lineLimit(2)
                }
            }
            Spacer(minLength: MXSpace.s)
            if let trailingText {
                Text(trailingText)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
            }
            MXIcon(.chevronRight, size: .meta)
                .foregroundStyle(theme.text3)
                .accessibilityHidden(true)
        }
        .padding(.horizontal, MXSpace.l)
        .padding(.vertical, MXSpace.s)
        .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
        .contentShape(Rectangle())
        .overlay(alignment: .bottom) {
            if showsDivider {
                MXHairline().padding(.leading, glyph == nil ? MXSpace.l : MXSpace.l + 28 + MXSpace.m)
            }
        }
    }
}

struct SettingsTextField: View {
    @Environment(\.mxTheme) private var theme
    let label: String
    let placeholder: String
    @Binding var text: String
    var secure: Bool = false
    var keyboard: UIKeyboardType = .default
    var contentType: UITextContentType?
    var identifier: String?

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            Text(label.uppercased())
                .mxFont(.eyebrow)
                .foregroundStyle(theme.text3)
                .accessibilityHidden(true)
            Group {
                if secure {
                    SecureField(placeholder, text: $text)
                } else {
                    TextField(placeholder, text: $text)
                }
            }
            .mxFont(.body)
            .foregroundStyle(theme.text1)
            .keyboardType(keyboard)
            .textContentType(contentType)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .padding(.horizontal, MXSpace.m)
            .frame(minHeight: MXHit.min)
            .background(theme.inkFill)
            .overlay(
                RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                    .strokeBorder(theme.inputBorder, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
            .accessibilityLabel(label)
            .accessibilityIdentifier(identifier ?? "settings.field.\(label)")
        }
    }
}

struct SettingsTextArea: View {
    @Environment(\.mxTheme) private var theme
    let label: String
    let placeholder: String
    @Binding var text: String
    var identifier: String?

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            Text(label.uppercased())
                .mxFont(.eyebrow)
                .foregroundStyle(theme.text3)
                .accessibilityHidden(true)
            TextField(placeholder, text: $text, axis: .vertical)
                .lineLimit(4...12)
                .mxFont(.body)
                .foregroundStyle(theme.text1)
                .padding(MXSpace.m)
                .background(theme.inkFill)
                .overlay(
                    RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                        .strokeBorder(theme.inputBorder, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
                .accessibilityLabel(label)
                .accessibilityIdentifier(identifier ?? "settings.field.\(label)")
        }
    }
}

struct SettingsServerSections: View {
    @Environment(\.mxTheme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            MXSectionHeader("Shared with your computer")
            Text("Stored by mxr on your server. Changes apply to every device.")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.bottom, MXSpace.s)
            HomeCard {
                NavigationLink(value: AppRoute.accounts) {
                    SettingsLinkRow(glyph: .accounts, title: "Accounts", detail: "Mailboxes connected to mxr.")
                }
                .buttonStyle(.mxRow)
                .accessibilityIdentifier("settings.accounts")
                ForEach(Array(SettingsSectionID.allCases.enumerated()), id: \.element) { index, section in
                    NavigationLink(value: AppRoute.settingsSection(section)) {
                        SettingsLinkRow(
                            glyph: section.glyph,
                            title: section.title,
                            detail: section.detail,
                            showsDivider: index < SettingsSectionID.allCases.count - 1
                        )
                    }
                    .buttonStyle(.mxRow)
                    .accessibilityIdentifier("settings.section.\(section.rawValue)")
                }
            }
            .padding(.bottom, MXSpace.m)
        }
    }
}

struct SettingsSectionView: View {
    let section: SettingsSectionID

    var body: some View {
        switch section {
        case .compose: ComposeSettingsView()
        case .snippets: SnippetsSettingsView()
        case .languageModel: LanguageModelSettingsView()
        case .voice: VoiceSettingsView()
        case .sound: SoundSettingsView()
        case .marginalia: MarginaliaSettingsView()
        case .devices: DevicesSettingsView()
        }
    }
}
