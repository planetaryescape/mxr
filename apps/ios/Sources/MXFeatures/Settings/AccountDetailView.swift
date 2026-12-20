import SwiftUI

struct AccountDetailView: View {
    let accountID: String

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    @State private var load: SettingsLoad<MxrAccountDetail?> = .loading
    @State private var addresses: SettingsLoad<[MxrAccountAddressItem]> = .loading
    @State private var labelCount: Int?
    @State private var signatures: [MxrSignature] = []
    @State private var signatureDefaults: [MxrSignatureDefault] = []
    @State private var signatureProblem: String?
    @State private var signIn = AccountSignInFlow()
    @State private var newAddress = ""
    @State private var busy: String?
    @State private var testResult: MxrAccountOperationResult?
    @State private var showsDisableConfirm = false
    @State private var showsRemove = false
    @State private var showsIdentity = false
    @State private var showsPassword = false
    @State private var showsErrorDetails = false
    @State private var addressToRemove: MxrAccountAddressItem?
    @State private var permission: MxrPermissionRequired?
    @State private var permissionAfterSheet: MxrPermissionRequired?

    var body: some View {
        SettingsScaffold(title) {
            switch load {
            case .loading:
                SettingsLoadingView(rows: 5)
            case .failed(let problem):
                SettingsProblemView(problem: problem) { Task { await reloadAll() } }
            case .loaded(nil):
                MXEmptyState(
                    title: "This account is gone.",
                    next: "It may have been removed from another device."
                )
            case .loaded(let account?):
                content(account)
            }
        }
        .refreshable { await reloadAll() }
        .task { await reloadAll() }
        .permissionSheet($permission) { Task { await reloadAll() } }
        .onDisappear {
            let flow = signIn
            let api = store.api
            Task { await flow.cancel(api: api) }
        }
        .alert(disableTitle, isPresented: $showsDisableConfirm) {
            Button("Disable", role: .destructive) { Task { await disable() } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("mxr stops syncing and sending for this account. Its mail stays on your computer.")
        }
        .confirmationDialog(
            "Remove \(addressToRemove?.email ?? "this address")?",
            isPresented: Binding(get: { addressToRemove != nil }, set: { if !$0 { addressToRemove = nil } }),
            titleVisibility: .visible,
            presenting: addressToRemove
        ) { address in
            Button("Remove", role: .destructive) { Task { await removeAddress(address) } }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("You can no longer send mail from this address until you add it again.")
        }
        .sheet(isPresented: $showsRemove, onDismiss: showPermissionAfterSheet) {
            if let account = load.value ?? nil {
                RemoveAccountSheet(account: account, onPermission: { permissionAfterSheet = $0 }) {
                    showsRemove = false
                    Task {
                        _ = try? await store.reloadAccountDetails()
                        dismiss()
                    }
                }
            }
        }
        .sheet(isPresented: $showsIdentity, onDismiss: showPermissionAfterSheet) {
            if let account = load.value ?? nil {
                AccountIdentitySheet(account: account, onPermission: { permissionAfterSheet = $0 }) {
                    Task { await reloadAll() }
                }
            }
        }
        .sheet(isPresented: $showsPassword, onDismiss: showPermissionAfterSheet) {
            if let account = load.value ?? nil {
                AccountPasswordSheet(account: account, onPermission: { permissionAfterSheet = $0 }) {
                    Task { await reloadAll() }
                }
            }
        }
    }

    private var title: String {
        (load.value ?? nil)?.displayName ?? "Account"
    }

    private var disableTitle: String {
        "Disable \((load.value ?? nil)?.email ?? "this account")?"
    }

    @ViewBuilder
    private func content(_ account: MxrAccountDetail) -> some View {
        header(account)
        if signIn.isActive {
            HomeSectionTitle("Sign in")
            AccountSignInPanel(flow: signIn, provider: account.oauthProvider?.rawValue ?? "provider") {
                store.settingsToast("Signed in again")
                Task { await reloadAll() }
            }
        }
        syncSection(account)
        mailboxSection(account)
        identitySection(account)
        signatureSection(account)
        manageSection(account)
    }

    private func header(_ account: MxrAccountDetail) -> some View {
        HStack(spacing: MXSpace.m) {
            MXAccountMark(tag: tag(account), slot: slot(account))
            VStack(alignment: .leading, spacing: 2) {
                Text(account.email)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .textSelection(.enabled)
                Text(headerFacts(account))
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.l)
    }

    private func headerFacts(_ account: MxrAccountDetail) -> String {
        var facts = [account.providerTitle]
        if account.is_default { facts.append("Default") }
        if !account.enabled { facts.append("Disabled") }
        return facts.joined(separator: " · ")
    }

    private func tag(_ account: MxrAccountDetail) -> String {
        account.identity?.tag ?? String(account.displayName.prefix(1)).uppercased()
    }

    private func slot(_ account: MxrAccountDetail) -> MXAccountSlot {
        account.identity?.color.map(MXAccountSlot.resolve) ?? store.accountSlot(for: account.account_id)
    }

    @ViewBuilder
    private func syncSection(_ account: MxrAccountDetail) -> some View {
        let freshness = store.freshness?.accounts.first { $0.account_id == account.account_id }
        let reading = AccountSyncHealth.reading(freshness, staleAfterSecs: store.freshness?.stale_after_secs ?? 900)
        HomeSectionTitle("Sync")
        HomeCard {
            if !account.enabled {
                SettingsRow(title: "Paused", detail: "This account is disabled, so mxr does not sync it.", showsDivider: false)
            } else if let reading {
                SettingsRow(title: reading.words, detail: reading.reason) {
                    MXLiveDot(tone: reading.tone == .secondary ? .ok : reading.tone)
                }
                SettingsRow(title: "Last good sync", showsDivider: freshness?.last_sync_error?.retry_at != nil) {
                    Text(freshness?.last_sync_ok_at.map { AccountSyncHealth.ago($0, now: Date()) } ?? "Never")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                }
                if let retry = freshness?.last_sync_error?.retry_at {
                    SettingsRow(title: "Next try", showsDivider: false) {
                        Text(retry.formatted(date: .omitted, time: .shortened))
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                    }
                }
            } else {
                SettingsRow(title: "No sync reading yet.", showsDivider: false)
            }
        }
        VStack(alignment: .leading, spacing: MXSpace.s) {
            if account.enabled, let reading, reading.isFailing || reading.needsSignIn {
                fixAction(account, reading: reading)
            }
            if let message = freshness?.last_sync_error?.message, !message.isEmpty {
                Button {
                    withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) { showsErrorDetails.toggle() }
                } label: {
                    HStack(spacing: MXSpace.xxs) {
                        Text("Error details")
                        MXIcon(showsErrorDetails ? .chevronDown : .chevronRight, size: .meta)
                            .accessibilityHidden(true)
                    }
                    .mxFont(.meta)
                }
                .buttonStyle(MXQuietButtonStyle(tone: .faint))
                if showsErrorDetails {
                    Text(message)
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text3)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if account.oauthProvider != nil && !(reading?.needsSignIn ?? false) {
                Button("Sign in again") { startSignIn(account) }
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    .disabled(signIn.isActive || store.isSampleMode)
                    .accessibilityIdentifier("accounts.detail.reauth")
            }
            Button(busy == "test" ? "Testing connection" : "Test connection") {
                Task { await test(account) }
            }
            .buttonStyle(MXQuietButtonStyle(tone: .signal))
            .disabled(busy != nil || store.isSampleMode)
            .accessibilityIdentifier("accounts.detail.test")
            if let testResult {
                testResultView(testResult)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.s)
    }

    @ViewBuilder
    private func fixAction(_ account: MxrAccountDetail, reading: AccountSyncHealth.Reading) -> some View {
        if reading.needsSignIn, account.oauthProvider != nil {
            MXPrimaryButton("Sign in again", glyph: .key, fullWidth: true) { startSignIn(account) }
                .disabled(signIn.isActive || store.isSampleMode)
                .accessibilityIdentifier("accounts.detail.fix.signin")
        } else if reading.needsSignIn, account.usesPassword {
            MXPrimaryButton("Update password", glyph: .key, fullWidth: true) { if canManage() { showsPassword = true } }
                .disabled(store.isSampleMode)
                .accessibilityIdentifier("accounts.detail.fix.password")
        } else {
            MXSecondaryButton("Sync now", glyph: .retry, fullWidth: true) {
                Task {
                    await store.triggerServerSync()
                    await reloadAll()
                }
            }
            .disabled(store.isSampleMode)
            .accessibilityIdentifier("accounts.detail.fix.sync")
        }
    }

    private func testResultView(_ result: MxrAccountOperationResult) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            Text(result.summary.isEmpty ? (result.ok ? "Connection works." : "The connection test failed.") : result.summary)
                .mxFont(.meta)
                .foregroundStyle(result.ok ? theme.ok : theme.danger)
                .fixedSize(horizontal: false, vertical: true)
            ForEach(result.failedSteps, id: \.0) { step, detail in
                Text("\(step): \(detail)")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("accounts.detail.test.result")
    }

    private func mailboxSection(_ account: MxrAccountDetail) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HomeSectionTitle("Mailbox")
            HomeCard {
                SettingsRow(title: "Provider") { value(account.providerTitle) }
                SettingsRow(title: "Sending") {
                    value(account.capabilities.supports_send ? (account.send_kind ?? "Yes") : "Read only")
                }
                if account.capabilities.labels {
                    SettingsRow(title: "Labels") {
                        if let labelCount {
                            value("\(labelCount)")
                        } else {
                            ProgressView().tint(theme.text3)
                        }
                    }
                }
                SettingsRow(title: "Status", showsDivider: false) {
                    value(account.enabled ? "Enabled" : "Disabled")
                }
            }
        }
    }

    private func value(_ text: String) -> some View {
        Text(text)
            .mxFont(.meta)
            .foregroundStyle(theme.text2)
            .multilineTextAlignment(.trailing)
    }

    @ViewBuilder
    private func identitySection(_ account: MxrAccountDetail) -> some View {
        HomeSectionTitle("Sending identity")
        HomeCard {
            Button {
                if canManage() { showsIdentity = true }
            } label: {
                HStack(spacing: MXSpace.m) {
                    Text("Colour and tag")
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                    Spacer()
                    MXAccountMark(tag: tag(account), slot: slot(account))
                    MXIcon(.chevronRight, size: .meta)
                        .foregroundStyle(theme.text3)
                        .accessibilityHidden(true)
                }
                .padding(.horizontal, MXSpace.l)
                .frame(maxWidth: .infinity, minHeight: 50)
                .contentShape(Rectangle())
                .overlay(alignment: .bottom) { MXHairline().padding(.leading, MXSpace.l) }
            }
            .buttonStyle(.mxRow)
            .disabled(!account.isFullyEditable || store.isSampleMode)
            .accessibilityIdentifier("accounts.detail.identity")

            switch addresses {
            case .loading:
                SettingsRow(title: "Loading addresses") { ProgressView().tint(theme.text3) }
            case .failed(let problem):
                SettingsRow(title: problem.title, detail: problem.detail) {
                    Button("Retry") { Task { await loadAddresses(account) } }
                        .buttonStyle(MXQuietButtonStyle(tone: .signal))
                }
            case .loaded(let items):
                if items.isEmpty {
                    SettingsRow(title: account.email, detail: "Only this address.")
                }
                ForEach(items) { address in
                    addressRow(address, account: account)
                }
            }
            HStack(spacing: MXSpace.s) {
                TextField("alias@example.com", text: $newAddress)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .keyboardType(.emailAddress)
                    .textContentType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.done)
                    .onSubmit { Task { await addAddress(account) } }
                    .accessibilityLabel("New send-as address")
                    .accessibilityIdentifier("accounts.detail.address.new")
                Button(busy == "address-add" ? "Adding" : "Add") { Task { await addAddress(account) } }
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    .disabled(!isValidAddress || busy != nil || store.isSampleMode)
                    .accessibilityIdentifier("accounts.detail.address.add")
            }
            .padding(.horizontal, MXSpace.l)
            .frame(minHeight: 50)
        }
        SettingsNote("Extra addresses you can send from with this account.")
    }

    private var isValidAddress: Bool {
        let trimmed = newAddress.trimmingCharacters(in: .whitespaces)
        return trimmed.contains("@") && !trimmed.contains(" ") && trimmed.count > 3
    }

    private func addressRow(_ address: MxrAccountAddressItem, account: MxrAccountDetail) -> some View {
        SettingsRow(title: address.email, detail: address.is_primary ? "Primary" : nil) {
            Menu {
                if !address.is_primary {
                    Button {
                        Task { await makePrimary(address, account: account) }
                    } label: {
                        Label("Make primary", systemImage: MXGlyph.check.systemName)
                    }
                }
                Button(role: .destructive) {
                    if canManage() { addressToRemove = address }
                } label: {
                    Label("Remove", systemImage: MXGlyph.trash.systemName)
                }
            } label: {
                MXIcon(.more, size: .row)
                    .foregroundStyle(theme.text2)
                    .frame(width: MXHit.min, height: MXHit.min)
                    .contentShape(Rectangle())
            }
            .disabled(busy != nil || store.isSampleMode)
            .accessibilityLabel("Actions for \(address.email)")
            .accessibilityIdentifier("accounts.detail.address.\(address.email)")
        }
    }

    @ViewBuilder
    private func signatureSection(_ account: MxrAccountDetail) -> some View {
        HomeSectionTitle("Signature")
        HomeCard {
            ForEach(Array(MxrSignatureKind.allCases.enumerated()), id: \.element) { index, kind in
                signatureRow(kind, account: account, showsDivider: index < MxrSignatureKind.allCases.count - 1)
            }
        }
        if let signatureProblem {
            SettingsNote(signatureProblem, tone: .danger)
        } else if signatures.isEmpty {
            SettingsNote("No signatures yet. Add one in Settings, Compose and signatures.")
        }
    }

    private func signatureRow(_ kind: MxrSignatureKind, account: MxrAccountDetail, showsDivider: Bool) -> some View {
        let own = signatureDefaults.first { $0.kind == kind.rawValue && $0.account_id == account.account_id && $0.from_email == nil }
        let general = signatureDefaults.first { $0.kind == kind.rawValue && $0.isGeneral }
        let detail: String
        if let own {
            detail = own.signature.name
        } else if let general {
            detail = "General default: \(general.signature.name)"
        } else {
            detail = "None"
        }
        return SettingsRow(title: kind.title, detail: detail, showsDivider: showsDivider) {
            Menu {
                ForEach(signatures) { signature in
                    Button {
                        Task { await setSignature(signature.name, kind: kind, account: account) }
                    } label: {
                        if own?.signature.name == signature.name {
                            Label(signature.name, systemImage: MXGlyph.check.systemName)
                        } else {
                            Text(signature.name)
                        }
                    }
                }
                if own != nil {
                    Divider()
                    Button("Use the general default") {
                        Task { await clearSignature(kind, account: account) }
                    }
                }
            } label: {
                Text("Change")
                    .mxFont(.control)
                    .foregroundStyle(theme.signal)
                    .frame(minHeight: MXHit.min)
            }
            .disabled(signatures.isEmpty || busy != nil || store.isSampleMode)
            .accessibilityIdentifier("accounts.detail.signature.\(kind.rawValue)")
        }
    }

    @ViewBuilder
    private func manageSection(_ account: MxrAccountDetail) -> some View {
        HomeSectionTitle("Manage")
        VStack(alignment: .leading, spacing: MXSpace.m) {
            if !account.is_default {
                MXSecondaryButton(busy == "default" ? "Making default" : "Make default", glyph: .check, fullWidth: true) {
                    Task { await makeDefault(account) }
                }
                .disabled(busy != nil || account.key == nil || store.isSampleMode)
                .accessibilityIdentifier("accounts.detail.default")
            }
            if account.enabled {
                MXSecondaryButton("Disable", fullWidth: true) { if canManage() { showsDisableConfirm = true } }
                    .disabled(busy != nil || account.key == nil || store.isSampleMode)
                    .accessibilityIdentifier("accounts.detail.disable")
            } else if account.isFullyEditable {
                MXSecondaryButton(busy == "enable" ? "Enabling" : "Enable", fullWidth: true) {
                    Task { await enable(account) }
                }
                .disabled(busy != nil || store.isSampleMode)
                .accessibilityIdentifier("accounts.detail.enable")
            }
            if account.usesPassword && !(AccountSyncHealth.reading(store.freshness?.accounts.first { $0.account_id == account.account_id }, staleAfterSecs: store.freshness?.stale_after_secs ?? 900)?.needsSignIn ?? false) {
                MXSecondaryButton("Update password", glyph: .key, fullWidth: true) { if canManage() { showsPassword = true } }
                    .disabled(busy != nil || store.isSampleMode)
                    .accessibilityIdentifier("accounts.detail.password")
            }
            MXDestructiveButton("Remove account", glyph: .trash, fullWidth: true) { if canManage() { showsRemove = true } }
                .disabled(busy != nil || account.key == nil || store.isSampleMode)
                .accessibilityIdentifier("accounts.detail.remove")
        }
        .padding(.horizontal, MXSpace.pageX)
    }

    private func canManage() -> Bool {
        guard store.hasCapability(MxrRemoteCapability.admin) else {
            permission = store.permissionNeeded(MxrRemoteCapability.admin)
            return false
        }
        return true
    }

    private func showPermissionAfterSheet() {
        guard let needed = permissionAfterSheet else { return }
        permissionAfterSheet = nil
        permission = needed
    }

    private func startSignIn(_ account: MxrAccountDetail) {
        guard !store.isSampleMode else { return }
        guard account.oauthProvider != nil, canManage() else { return }
        Task { await signIn.start(api: store.api, config: account.config(), reauthorize: true) }
    }

    private func reloadAll() async {
        do {
            let all = try await store.reloadAccountDetails()
            let account = all.first { $0.account_id == accountID || $0.key == accountID }
            load = .loaded(account)
            guard let account else { return }
            await loadAddresses(account)
            await loadSignatures()
            await loadLabelCount(account)
        } catch {
            if case .loaded = load { return }
            load = .failed(SettingsProblem(error, doing: "load this account"))
        }
    }

    private func loadAddresses(_ account: MxrAccountDetail) async {
        if store.isSampleMode {
            addresses = .loaded(SampleSettingsProvider.addresses(accountID: account.account_id))
            return
        }
        do {
            let loaded = try await store.api.fetchAccountAddresses(accountID: account.account_id)
            addresses = .loaded(loaded)
            await store.updateAccountAddresses(loaded, for: account.account_id)
        } catch {
            addresses = .failed(SettingsProblem(error, doing: "load addresses"))
        }
    }

    private func loadSignatures() async {
        if store.isSampleMode {
            signatures = SampleSettingsProvider.signatures()
            signatureDefaults = SampleSettingsProvider.signatureDefaults()
            return
        }
        do {
            let api = store.api
            async let list = api.fetchSignatures()
            async let defaults = api.fetchSignatureDefaults()
            signatures = try await list
            signatureDefaults = try await defaults
            signatureProblem = nil
        } catch {
            signatureProblem = SettingsProblem(error, doing: "load signatures").message
        }
    }

    private func loadLabelCount(_ account: MxrAccountDetail) async {
        guard account.capabilities.labels else { return }
        if store.isSampleMode {
            labelCount = SampleSettingsProvider.labelCount(accountID: account.account_id)
            return
        }
        labelCount = try? await store.api.countAccountLabels(accountID: account.account_id)
    }

    private func run(_ id: String, doing action: String, manages: Bool = true, _ work: () async throws -> String?) async {
        guard !store.isSampleMode else { return }
        if manages, !canManage() { return }
        busy = id
        defer { busy = nil }
        do {
            if let message = try await work() {
                store.settingsToast(message)
            }
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            MXHaptics.shared.failure()
            store.settingsToast(SettingsProblem(error, doing: action).message, glyph: .warning)
        }
    }

    private func test(_ account: MxrAccountDetail) async {
        testResult = nil
        await run("test", doing: "test the connection") {
            let result = try await store.api.testAccount(account.config())
            testResult = result
            if !result.ok { MXHaptics.shared.failure() }
            return nil
        }
    }

    private func makeDefault(_ account: MxrAccountDetail) async {
        guard let key = account.key else { return }
        await run("default", doing: "change the default account") {
            let result = try await store.api.setDefaultAccount(key: key)
            guard result.ok else { throw SettingsProblem(title: "Could not change the default account.", detail: result.summary) }
            await reloadAll()
            return "Default account updated"
        }
    }

    private func disable() async {
        guard let account = load.value ?? nil, let key = account.key else { return }
        await run("disable", doing: "disable the account") {
            let result = try await store.api.disableAccount(key: key)
            guard result.ok else { throw SettingsProblem(title: "Could not disable the account.", detail: result.summary) }
            await reloadAll()
            return "Account disabled"
        }
    }

    private func enable(_ account: MxrAccountDetail) async {
        await run("enable", doing: "enable the account") {
            let result = try await store.api.upsertAccount(account.config(enabled: true))
            guard result.ok || result.saved else { throw SettingsProblem(title: "Could not enable the account.", detail: result.summary) }
            await reloadAll()
            return result.ok ? "Account enabled" : result.summary
        }
    }

    private func addAddress(_ account: MxrAccountDetail) async {
        let email = newAddress.trimmingCharacters(in: .whitespaces)
        guard isValidAddress else { return }
        await run("address-add", doing: "add the address") {
            try await store.api.addAccountAddress(accountID: account.account_id, email: email)
            newAddress = ""
            await loadAddresses(account)
            return "Added \(email)"
        }
    }

    private func removeAddress(_ address: MxrAccountAddressItem) async {
        guard let account = load.value ?? nil else { return }
        addressToRemove = nil
        await run("address-remove", doing: "remove the address") {
            try await store.api.removeAccountAddress(accountID: account.account_id, email: address.email)
            await loadAddresses(account)
            return "Removed \(address.email)"
        }
    }

    private func makePrimary(_ address: MxrAccountAddressItem, account: MxrAccountDetail) async {
        await run("address-primary", doing: "change the primary address") {
            try await store.api.setPrimaryAccountAddress(accountID: account.account_id, email: address.email)
            await loadAddresses(account)
            return "Primary address updated"
        }
    }

    private func setSignature(_ name: String, kind: MxrSignatureKind, account: MxrAccountDetail) async {
        await run("signature", doing: "change the signature", manages: false) {
            try await store.api.setSignatureDefault(name: name, kind: kind, accountID: account.account_id)
            await loadSignatures()
            return "Signature for \(kind.title.lowercased()) updated"
        }
    }

    private func clearSignature(_ kind: MxrSignatureKind, account: MxrAccountDetail) async {
        await run("signature", doing: "change the signature", manages: false) {
            try await store.api.clearSignatureDefault(kind: kind, accountID: account.account_id)
            await loadSignatures()
            return "Uses the general default now"
        }
    }
}

struct RemoveAccountSheet: View {
    let account: MxrAccountDetail
    let onPermission: (MxrPermissionRequired) -> Void
    let onRemoved: () -> Void

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    @State private var purgeLocalData = false
    @State private var preview: SettingsLoad<MxrAccountOperationResult> = .loading
    @State private var previewedPurge: Bool?
    @State private var isApplying = false
    @State private var applyProblem: String?
    @State private var permission: MxrPermissionRequired?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: MXSpace.s) {
                Text("Remove \(account.displayName)?")
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)
                    .accessibilityAddTraits(.isHeader)
                Text("mxr forgets this account. Choose whether its synced mail is deleted from your computer too.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.xl)
            .padding(.bottom, MXSpace.l)
            MXHairline()
            VStack(alignment: .leading, spacing: MXSpace.m) {
                Toggle(isOn: $purgeLocalData) {
                    Text("Also delete this account's mail from your computer")
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                }
                .tint(theme.danger)
                .accessibilityIdentifier("accounts.remove.purge")
                Text("WHAT HAPPENS")
                    .mxFont(.eyebrow)
                    .foregroundStyle(theme.text3)
                switch preview {
                case .loading:
                    HStack(spacing: MXSpace.s) {
                        ProgressView().tint(theme.text3)
                        Text("Checking with your server.")
                            .mxFont(.body)
                            .foregroundStyle(theme.text2)
                    }
                case .failed(let problem):
                    Text(problem.message)
                        .mxFont(.body)
                        .foregroundStyle(theme.danger)
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Check again") { Task { await loadPreview() } }
                        .buttonStyle(MXQuietButtonStyle(tone: .signal))
                case .loaded(let result):
                    Text(result.summary)
                        .mxFont(.body)
                        .foregroundStyle(result.ok ? theme.text1 : theme.danger)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("accounts.remove.preview")
                }
                if let applyProblem {
                    Text(applyProblem)
                        .mxFont(.meta)
                        .foregroundStyle(theme.danger)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.l)
            Spacer(minLength: 0)
            MXHairline()
            VStack(spacing: MXSpace.s) {
                Button {
                    Task { await apply() }
                } label: {
                    HStack(spacing: MXSpace.s) {
                        if isApplying { ProgressView().tint(theme.danger) }
                        Text(purgeLocalData ? "Remove and delete mail" : "Remove")
                    }
                }
                .buttonStyle(MXSecondaryButtonStyle(fullWidth: true, tone: .danger))
                .disabled(!canApply)
                .accessibilityIdentifier("accounts.remove.apply")
                Button("Cancel") { dismiss() }
                    .buttonStyle(MXQuietButtonStyle(tone: .secondary))
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.l)
        }
        .background(theme.inkOverlay)
        .presentationDetents([.medium, .large])
        .presentationBackground(theme.inkOverlay)
        .presentationDragIndicator(.visible)
        .task(id: purgeLocalData) { await loadPreview() }
        .permissionSheet($permission) { Task { await loadPreview() } }
    }

    private var canApply: Bool {
        guard !isApplying, previewedPurge == purgeLocalData, case .loaded(let result) = preview else { return false }
        return result.ok
    }

    private func loadPreview() async {
        let purge = purgeLocalData
        preview = .loading
        previewedPurge = nil
        guard let key = account.key else {
            preview = .failed(SettingsProblem(title: "This account cannot be removed here.", detail: "It is not in mxr's config."))
            return
        }
        do {
            let result = try await store.api.removeAccount(key: key, purgeLocalData: purge, dryRun: true)
            guard purge == purgeLocalData else { return }
            preview = .loaded(result)
            previewedPurge = purge
        } catch {
            guard purge == purgeLocalData else { return }
            if let needed = MxrPermissionRequired.from(error) {
                onPermission(needed)
                dismiss()
                return
            }
            preview = .failed(SettingsProblem(error, doing: "preview the removal"))
        }
    }

    private func apply() async {
        guard canApply, let key = account.key, let purge = previewedPurge else { return }
        isApplying = true
        applyProblem = nil
        defer { isApplying = false }
        do {
            let result = try await store.api.removeAccount(key: key, purgeLocalData: purge, dryRun: false)
            guard result.ok else {
                applyProblem = result.summary
                MXHaptics.shared.failure()
                return
            }
            store.settingsToast(purge ? "Account removed and its mail deleted" : "Account removed", glyph: .trash)
            onRemoved()
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                onPermission(needed)
                dismiss()
                return
            }
            MXHaptics.shared.failure()
            permission = MxrPermissionRequired.from(error)
            applyProblem = SettingsProblem(error, doing: "remove the account").message
        }
    }
}

struct AccountIdentitySheet: View {
    let account: MxrAccountDetail
    let onPermission: (MxrPermissionRequired) -> Void
    let onSaved: () -> Void

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    @State private var slot: MXAccountSlot
    @State private var tag: String
    @State private var isSaving = false
    @State private var problem: String?
    @State private var permission: MxrPermissionRequired?

    init(account: MxrAccountDetail, onPermission: @escaping (MxrPermissionRequired) -> Void, onSaved: @escaping () -> Void) {
        self.account = account
        self.onPermission = onPermission
        self.onSaved = onSaved
        _slot = State(initialValue: account.identity?.color.map(MXAccountSlot.resolve) ?? .slate)
        _tag = State(initialValue: account.identity?.tag ?? "")
    }

    private var tagIsValid: Bool {
        (1...3).contains(tag.count) && tag.allSatisfy { $0.isASCII && ($0.isUppercase || $0.isNumber) }
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.l) {
                    Text("The mark shows which account a row belongs to when accounts mix.")
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .fixedSize(horizontal: false, vertical: true)
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: MXSpace.m), count: 4), spacing: MXSpace.m) {
                        ForEach(MXAccountSlot.allCases, id: \.self) { choice in
                            Button {
                                slot = choice
                            } label: {
                                MXAccountMark(tag: tag.isEmpty ? "A" : tag, slot: choice)
                                    .frame(maxWidth: .infinity, minHeight: MXHit.min)
                                    .overlay(
                                        RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                                            .strokeBorder(choice == slot ? theme.signal : theme.rule, lineWidth: choice == slot ? 2 : 1)
                                    )
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(choice.rawValue.capitalized)
                            .accessibilityAddTraits(choice == slot ? .isSelected : [])
                        }
                    }
                    SettingsTextField(label: "Tag", placeholder: "W", text: $tag, identifier: "accounts.identity.tag")
                        .onChange(of: tag) { _, next in
                            let cleaned = String(next.uppercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }.prefix(3))
                            if cleaned != next { tag = cleaned }
                        }
                    Text("One to three letters or digits.")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                    if let problem {
                        Text(problem)
                            .mxFont(.meta)
                            .foregroundStyle(theme.danger)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Button {
                        Task { await save() }
                    } label: {
                        HStack(spacing: MXSpace.s) {
                            if isSaving { ProgressView().tint(theme.onSignal) }
                            Text("Save")
                        }
                    }
                    .buttonStyle(.mxPrimaryFullWidth)
                    .disabled(!tagIsValid || isSaving)
                    .accessibilityIdentifier("accounts.identity.save")
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.l)
            }
            .background(theme.inkOverlay.ignoresSafeArea())
            .mxInlineTitle("Colour and tag")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(theme.text2)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .permissionSheet($permission)
    }

    private func save() async {
        guard let key = account.key else { return }
        isSaving = true
        problem = nil
        defer { isSaving = false }
        do {
            let result = try await store.api.setAccountIdentity(key: key, color: slot.rawValue, tag: tag)
            guard result.ok else {
                problem = result.summary
                MXHaptics.shared.failure()
                return
            }
            store.settingsToast("Colour and tag saved")
            onSaved()
            dismiss()
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                onPermission(needed)
                dismiss()
                return
            }
            MXHaptics.shared.failure()
            permission = MxrPermissionRequired.from(error)
            problem = SettingsProblem(error, doing: "save the colour and tag").message
        }
    }
}

struct AccountPasswordSheet: View {
    let account: MxrAccountDetail
    let onPermission: (MxrPermissionRequired) -> Void
    let onSaved: () -> Void

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    @State private var password = ""
    @State private var smtpPassword = ""
    @State private var isSaving = false
    @State private var problem: String?
    @State private var permission: MxrPermissionRequired?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.l) {
                    Text("mxr saves the new password on your computer, then reconnects \(account.email).")
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .fixedSize(horizontal: false, vertical: true)
                    SettingsTextField(label: "Password", placeholder: "Mail password", text: $password, secure: true, contentType: .password, identifier: "accounts.password.field")
                    if hasSeparateSend {
                        SettingsTextField(label: "Sending password", placeholder: "Leave empty to use the same", text: $smtpPassword, secure: true, contentType: .password)
                    }
                    if let problem {
                        Text(problem)
                            .mxFont(.meta)
                            .foregroundStyle(theme.danger)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Button {
                        Task { await save() }
                    } label: {
                        HStack(spacing: MXSpace.s) {
                            if isSaving { ProgressView().tint(theme.onSignal) }
                            Text("Save password")
                        }
                    }
                    .buttonStyle(.mxPrimaryFullWidth)
                    .disabled(password.isEmpty || isSaving)
                    .accessibilityIdentifier("accounts.password.save")
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.l)
            }
            .background(theme.inkOverlay.ignoresSafeArea())
            .mxInlineTitle("Update password")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(theme.text2)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .permissionSheet($permission)
    }

    private var hasSeparateSend: Bool {
        guard let sendRef = account.send?["password_ref"]?.stringValue else { return false }
        return sendRef != account.sync?["password_ref"]?.stringValue
    }

    private func withPassword(_ value: MxrJSONValue?, _ secret: String) -> MxrJSONValue? {
        guard case .object(var object)? = value, object["password_ref"] != nil else { return value }
        object["password"] = .string(secret)
        return .object(object)
    }

    private func save() async {
        isSaving = true
        problem = nil
        defer { isSaving = false }
        let base = account.config()
        let sendSecret = hasSeparateSend && !smtpPassword.isEmpty ? smtpPassword : password
        let config = MxrAccountConfigInput(
            key: base.key,
            name: base.name,
            email: base.email,
            enabled: base.enabled,
            is_default: base.is_default,
            sync: withPassword(base.sync, password),
            send: withPassword(base.send, sendSecret)
        )
        do {
            let result = try await store.api.repairAccount(config)
            guard result.ok else {
                problem = result.summary
                MXHaptics.shared.failure()
                return
            }
            store.settingsToast("Password saved")
            await store.triggerServerSync()
            onSaved()
            dismiss()
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                onPermission(needed)
                dismiss()
                return
            }
            MXHaptics.shared.failure()
            permission = MxrPermissionRequired.from(error)
            problem = SettingsProblem(error, doing: "save the password").message
        }
    }
}
