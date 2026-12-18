import SwiftUI

struct AddAccountView: View {
    enum Provider: String, CaseIterable, Identifiable {
        case gmail
        case outlook
        case microsoft365
        case icloud
        case fastmail
        case imap

        var id: String { rawValue }

        var title: String {
            switch self {
            case .gmail: "Gmail"
            case .outlook: "Outlook"
            case .microsoft365: "Microsoft 365"
            case .icloud: "iCloud Mail"
            case .fastmail: "Fastmail"
            case .imap: "Other IMAP"
            }
        }

        var detail: String {
            switch self {
            case .gmail: "Sign in with Google."
            case .outlook: "Outlook.com, Hotmail and Live, with a sign-in code."
            case .microsoft365: "Work or school Microsoft accounts, with a sign-in code."
            case .icloud: "Needs an app-specific password."
            case .fastmail: "Needs an app password."
            case .imap: "Any mailbox with IMAP and SMTP."
            }
        }

        var usesPassword: Bool {
            self == .icloud || self == .fastmail || self == .imap
        }

        var instructions: [String] {
            switch self {
            case .icloud:
                [
                    "Sign in at account.apple.com with your Apple Account.",
                    "Open Sign-In and Security, choose App-Specific Passwords, and create one named mxr.",
                    "Paste that password below instead of your Apple password."
                ]
            case .fastmail:
                [
                    "Open Fastmail Settings, then Privacy & Security, then Connected apps & API tokens.",
                    "Choose Manage app passwords and access, then create one with IMAP and SMTP access.",
                    "Paste that app password below instead of your Fastmail password."
                ]
            default:
                []
            }
        }

        func preset(_ form: inout MxrAccountConfigInput.ImapForm, email: String) {
            form.email = email
            form.name = email
            form.username = email
            switch self {
            case .icloud:
                form.imapHost = "imap.mail.me.com"
                form.smtpHost = "smtp.mail.me.com"
                let lower = email.lowercased()
                if lower.hasSuffix("@icloud.com") || lower.hasSuffix("@me.com") || lower.hasSuffix("@mac.com"),
                   let at = email.firstIndex(of: "@") {
                    form.imapUsername = String(email[..<at])
                }
            case .fastmail:
                form.imapHost = "imap.fastmail.com"
                form.smtpHost = "smtp.fastmail.com"
            default:
                break
            }
            form.imapPort = "993"
            form.smtpPort = "587"
        }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    @State private var provider: Provider?
    @State private var email = ""
    @State private var makeDefault = false
    @State private var didChooseDefault = false
    @State private var form = MxrAccountConfigInput.ImapForm()
    @State private var showsImapForm = false
    @State private var signIn = AccountSignInFlow()
    @State private var isSaving = false
    @State private var isTesting = false
    @State private var result: MxrAccountOperationResult?
    @State private var problem: String?
    @State private var permission: MxrPermissionRequired?

    var body: some View {
        SettingsScaffold("Add account") {
            if let permission {
                needsPermission(permission)
            } else if let provider {
                chosen(provider)
            } else {
                chooser
            }
        }
        .task {
            if !store.hasCapability(MxrRemoteCapability.admin) {
                permission = store.permissionNeeded(MxrRemoteCapability.admin)
            }
            guard !didChooseDefault else { return }
            didChooseDefault = true
            makeDefault = store.accounts.isEmpty
        }
        .onDisappear {
            let flow = signIn
            let api = store.api
            Task { await flow.cancel(api: api) }
        }
        .toolbar {
            if provider != nil && !isSaving {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Change provider") { reset() }
                        .foregroundStyle(theme.signal)
                        .disabled(signIn.session != nil && signIn.session?.isTerminal == false)
                }
            }
        }
    }

    private func needsPermission(_ needed: MxrPermissionRequired) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Adding an account changes the mail accounts on your computer, so this phone needs permission first.")
                .mxFont(.body)
                .foregroundStyle(theme.text2)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.l)
            HomeCard {
                PermissionNeededView(permission: needed) {
                    permission = nil
                }
                .padding(MXSpace.l)
            }
            .padding(.top, MXSpace.m)
        }
        .accessibilityIdentifier("accounts.add.permission")
    }

    private var chooser: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("mxr keeps a private copy of your mail on your computer, so search is instant and mail stays readable offline.")
                .mxFont(.body)
                .foregroundStyle(theme.text2)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.l)
            HomeSectionTitle("Choose your provider")
            HomeCard {
                ForEach(Array(Provider.allCases.enumerated()), id: \.element) { index, item in
                    Button {
                        provider = item
                    } label: {
                        SettingsLinkRow(glyph: nil, title: item.title, detail: item.detail, showsDivider: index < Provider.allCases.count - 1)
                    }
                    .buttonStyle(.mxRow)
                    .accessibilityIdentifier("accounts.add.provider.\(item.rawValue)")
                }
            }
        }
    }

    @ViewBuilder
    private func chosen(_ provider: Provider) -> some View {
        HomeSectionTitle(provider.title)
        if signIn.isActive {
            AccountSignInPanel(flow: signIn, provider: provider == .gmail ? "Google" : "Microsoft") {
                Task { await finished("Account connected") }
            }
        } else if provider.usesPassword && showsImapForm {
            imapForm(provider)
        } else {
            emailStep(provider)
        }
    }

    private func emailStep(_ provider: Provider) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            SettingsTextField(
                label: "Email address",
                placeholder: "you@example.com",
                text: $email,
                keyboard: .emailAddress,
                contentType: .emailAddress,
                identifier: "accounts.add.email"
            )
            defaultToggle
            if let problem {
                problemText(problem)
            }
            MXPrimaryButton("Continue", fullWidth: true) { continueTapped(provider) }
                .disabled(!emailLooksValid)
                .accessibilityIdentifier("accounts.add.continue")
            if provider == .gmail {
                Text("Google's sign-in page opens here. Approve access, and mxr saves the account on your computer.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .fixedSize(horizontal: false, vertical: true)
            } else if !provider.usesPassword {
                Text("You get a code to enter on Microsoft's sign-in page. Open it in Safari, sign in, then come back here.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
    }

    private var defaultToggle: some View {
        Toggle(isOn: $makeDefault) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Make this the default account")
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                Text("New mail is sent from it unless you choose another.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
            }
        }
        .tint(theme.signal)
        .accessibilityIdentifier("accounts.add.default")
    }

    private var emailLooksValid: Bool {
        let trimmed = email.trimmingCharacters(in: .whitespaces)
        return trimmed.contains("@") && !trimmed.contains(" ") && trimmed.count > 3
    }

    private func continueTapped(_ provider: Provider) {
        let address = email.trimmingCharacters(in: .whitespaces)
        problem = nil
        switch provider {
        case .outlook, .microsoft365:
            let config = MxrAccountConfigInput.outlook(email: address, work: provider == .microsoft365, isDefault: makeDefault)
            Task { await signIn.start(api: store.api, config: config, reauthorize: false) }
        case .icloud, .fastmail, .imap:
            var next = MxrAccountConfigInput.ImapForm()
            provider.preset(&next, email: address)
            form = next
            showsImapForm = true
        case .gmail:
            let config = MxrAccountConfigInput.gmail(email: address, isDefault: makeDefault)
            Task { await signIn.start(api: store.api, config: config, reauthorize: false) }
        }
    }

    private func imapForm(_ provider: Provider) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            if !provider.instructions.isEmpty {
                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    ForEach(Array(provider.instructions.enumerated()), id: \.offset) { index, line in
                        Text("\(index + 1). \(line)")
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            SettingsTextField(label: "Name", placeholder: "Personal", text: $form.name, identifier: "accounts.add.imap.name")
            SettingsTextField(label: "Email address", placeholder: "you@example.com", text: $form.email, keyboard: .emailAddress, contentType: .emailAddress, identifier: "accounts.add.imap.email")
            SettingsTextField(label: "User name", placeholder: "Usually your email address", text: $form.username, contentType: .username, identifier: "accounts.add.imap.username")
            if provider == .icloud {
                SettingsTextField(label: "IMAP user name", placeholder: "Leave empty to use the user name", text: $form.imapUsername)
            }
            SettingsTextField(label: "Password", placeholder: provider == .imap ? "Mail password" : "App password", text: $form.password, secure: true, contentType: .password, identifier: "accounts.add.imap.password")
            if provider == .imap {
                HStack(spacing: MXSpace.m) {
                    SettingsTextField(label: "IMAP server", placeholder: "imap.example.com", text: $form.imapHost, keyboard: .URL, identifier: "accounts.add.imap.host")
                    SettingsTextField(label: "Port", placeholder: "993", text: $form.imapPort, keyboard: .numberPad)
                        .frame(width: 88)
                }
                HStack(spacing: MXSpace.m) {
                    SettingsTextField(label: "SMTP server", placeholder: "smtp.example.com", text: $form.smtpHost, keyboard: .URL, identifier: "accounts.add.smtp.host")
                    SettingsTextField(label: "Port", placeholder: "587", text: $form.smtpPort, keyboard: .numberPad)
                        .frame(width: 88)
                }
                SettingsTextField(label: "Sending password", placeholder: "Leave empty to use the same", text: $form.smtpPassword, secure: true, contentType: .password)
            }
            defaultToggle
            if let formProblem = form.problem, !form.password.isEmpty || !form.imapHost.isEmpty {
                Text(formProblem)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
            }
            if let result {
                resultView(result)
            }
            if let problem {
                problemText(problem)
            }
            Button {
                Task { await testImap() }
            } label: {
                HStack(spacing: MXSpace.s) {
                    if isTesting { ProgressView().tint(theme.text1) }
                    Text("Test connection")
                }
            }
            .buttonStyle(MXSecondaryButtonStyle(fullWidth: true))
            .disabled(form.problem != nil || isTesting || isSaving)
            .accessibilityIdentifier("accounts.add.imap.test")
            Button {
                Task { await saveImap() }
            } label: {
                HStack(spacing: MXSpace.s) {
                    if isSaving { ProgressView().tint(theme.onSignal) }
                    Text("Connect account")
                }
            }
            .buttonStyle(.mxPrimaryFullWidth)
            .disabled(form.problem != nil || isTesting || isSaving)
            .accessibilityIdentifier("accounts.add.imap.save")
            Text("mxr keeps the password in its secrets file on your computer.")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, MXSpace.pageX)
    }

    private func resultView(_ result: MxrAccountOperationResult) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            Text(result.summary.isEmpty ? (result.ok ? "Connection works." : "The connection test failed.") : result.summary)
                .mxFont(.body)
                .foregroundStyle(result.ok ? theme.ok : theme.danger)
                .fixedSize(horizontal: false, vertical: true)
            ForEach(Array(result.failedSteps.enumerated()), id: \.offset) { _, item in
                Text("\(item.0): \(item.1)")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("accounts.add.imap.result")
    }

    private func problemText(_ text: String) -> some View {
        Text(text)
            .mxFont(.meta)
            .foregroundStyle(theme.danger)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func reset() {
        Task { await signIn.cancel(api: store.api) }
        provider = nil
        showsImapForm = false
        result = nil
        problem = nil
    }

    private func testImap() async {
        isTesting = true
        result = nil
        problem = nil
        defer { isTesting = false }
        do {
            let outcome = try await store.api.testAccount(.imap(form, isDefault: makeDefault))
            result = outcome
            if !outcome.ok { MXHaptics.shared.failure() }
        } catch {
            if store.askForPermission(ifNeededBy: error) { return }
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            problem = SettingsProblem(error, doing: "test the connection").message
        }
    }

    private func saveImap() async {
        isSaving = true
        result = nil
        problem = nil
        defer { isSaving = false }
        let config = MxrAccountConfigInput.imap(form, isDefault: makeDefault)
        do {
            let test = try await store.api.testAccount(config)
            guard test.ok else {
                result = test
                MXHaptics.shared.failure()
                return
            }
            let saved = try await store.api.upsertAccount(config)
            guard saved.ok else {
                result = saved
                MXHaptics.shared.failure()
                return
            }
            await finished("Account connected")
        } catch {
            if store.askForPermission(ifNeededBy: error) { return }
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            problem = SettingsProblem(error, doing: "connect the account").message
        }
    }

    private func finished(_ message: String) async {
        MXHaptics.shared.pairingApproved()
        store.settingsToast(message)
        _ = try? await store.reloadAccountDetails()
        await store.triggerServerSync()
        dismiss()
    }
}
