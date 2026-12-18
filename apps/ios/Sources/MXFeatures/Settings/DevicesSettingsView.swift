import SwiftUI

struct DevicesSettingsView: View {
    enum ActiveSheet: Identifiable {
        case pairing(MxrAdminPairing)
        case revoke(MxrAdminClient, isKey: Bool)
        case createKey
        case permission(MxrPermissionRequired)

        var id: String {
            switch self {
            case .pairing(let pairing): "pairing.\(pairing.request_id)"
            case .revoke(let client, _): "revoke.\(client.client_id)"
            case .createKey: "create-key"
            case .permission(let permission): "permission.\(permission.id)"
            }
        }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var load: SettingsLoad<MxrRemoteAdminOverview> = .loading
    @State private var sheet: ActiveSheet?
    @State private var busyID: String?
    @State private var isApplying = false
    @State private var pendingBrowserApproval: MxrAdminBrowserApproval?
    @State private var pendingBrowserDenial: MxrAdminBrowserApproval?
    @State private var pendingPasskeyRemoval: MxrAdminPasskey?
    @State private var loadPermission: MxrPermissionRequired?

    private let commands: [(String, String)] = [
        ("List devices and phones", "mxr serve clients"),
        ("Remove one", "mxr serve clients revoke <id> --confirm"),
        ("List access keys", "mxr serve key list"),
        ("Create an access key", "mxr serve key create <name>"),
        ("Revoke an access key", "mxr serve key revoke <id> --confirm")
    ]

    private var canManage: Bool {
        store.isSampleMode || (store.credentials?.capabilities.contains(MxrRemoteCapability.admin) ?? false)
    }

    private var ownCapabilities: [String] {
        store.isSampleMode ? MxrRemoteCapability.mailOrder : (store.credentials?.capabilities ?? [])
    }

    var body: some View {
        SettingsScaffold("Devices and access keys") {
            thisPhone
            if canManage {
                management
            } else {
                needsAdmin
            }
            computerCommands
        }
        .refreshable { await reload() }
        .task(id: canManage) { await reload() }
        .sheet(item: $sheet) { item in
            sheetContent(item)
        }
        .confirmationDialog(
            "Approve sign-in on \(pendingBrowserApproval?.device_name ?? "this browser")?",
            isPresented: Binding(get: { pendingBrowserApproval != nil }, set: { if !$0 { pendingBrowserApproval = nil } }),
            titleVisibility: .visible,
            presenting: pendingBrowserApproval
        ) { approval in
            Button("Approve sign-in") {
                Task { await approveBrowser(approval) }
            }
            .accessibilityIdentifier("devices.browser.approve.confirm")
        } message: { approval in
            Text("Approve only if that browser shows the code \(approval.code).")
        }
        .confirmationDialog(
            "Deny sign-in on \(pendingBrowserDenial?.device_name ?? "this browser")?",
            isPresented: Binding(get: { pendingBrowserDenial != nil }, set: { if !$0 { pendingBrowserDenial = nil } }),
            titleVisibility: .visible,
            presenting: pendingBrowserDenial
        ) { approval in
            Button("Deny sign-in", role: .destructive) {
                Task { await denyBrowser(approval) }
            }
            .accessibilityIdentifier("devices.browser.deny.confirm")
        } message: { _ in
            Text("The browser stays signed out. It can ask again.")
        }
        .confirmationDialog(
            "Remove the passkey \(pendingPasskeyRemoval?.name ?? "")?",
            isPresented: Binding(get: { pendingPasskeyRemoval != nil }, set: { if !$0 { pendingPasskeyRemoval = nil } }),
            titleVisibility: .visible,
            presenting: pendingPasskeyRemoval
        ) { passkey in
            Button("Remove passkey", role: .destructive) {
                Task { await removePasskey(passkey) }
            }
            .accessibilityIdentifier("devices.passkey.remove.confirm")
        } message: { _ in
            Text("Browsers that use it must sign in another way. Browsers already signed in stay signed in.")
        }
    }

    private var thisPhone: some View {
        Group {
            HomeSectionTitle("This phone")
            HomeCard {
                SettingsRow(title: "Name", showsDivider: true) {
                    trailing(store.credentials?.deviceName ?? UIDevice.current.name)
                }
                SettingsRow(title: "Server", showsDivider: true) {
                    trailing(store.credentials?.serverURL ?? "Not connected")
                }
                SettingsRow(title: "Can do", showsDivider: false) {
                    trailing(capabilityNames(store.credentials?.capabilities ?? []))
                }
            }
            SettingsNote("To remove this phone, use Sign out of this server at the bottom of Settings.")
        }
    }

    private var needsAdmin: some View {
        Group {
            HomeSectionTitle("Other devices, passkeys and keys")
            HomeCard {
                PermissionNeededView(permission: store.permissionNeeded(MxrRemoteCapability.admin)) {
                    Task { await reload() }
                }
                .padding(MXSpace.l)
            }
            SettingsNote("Manage this computer lets this phone approve new devices, remove old ones, create access keys, sign in to mail accounts, choose who answers in Ask and run search indexing. Only your computer can turn it on.")
            WebFallbackCard(
                title: "Manage devices in the web app",
                explanation: "The web app lists signed-in browsers, phones and passkeys, and approves new devices.",
                webPath: "/settings/devices"
            )
            .padding(.top, MXSpace.s)
        }
    }

    @ViewBuilder
    private var management: some View {
        switch load {
        case .loading:
            SettingsLoadingView()
        case .failed(let problem):
            if let loadPermission {
                HomeCard {
                    PermissionNeededView(permission: loadPermission) {
                        Task { await reload() }
                    }
                    .padding(MXSpace.l)
                }
                .padding(.top, MXSpace.m)
            } else {
                SettingsProblemView(problem: problem) { Task { await reload() } }
            }
        case .loaded(let overview):
            loaded(overview)
        }
    }

    @ViewBuilder
    private func loaded(_ overview: MxrRemoteAdminOverview) -> some View {
        let pairings = overview.openPairings()
        let approvals = overview.openBrowserApprovals()
        let devices = overview.activeDevices()
        let keys = overview.activeKeys()

        HomeSectionTitle("Waiting for approval")
        if pairings.isEmpty && approvals.isEmpty {
            SettingsNote("Nothing is waiting. New phones and browsers that ask to connect show up here.")
        } else {
            HomeCard {
                ForEach(Array(pairings.enumerated()), id: \.element.id) { index, pairing in
                    pairingRow(pairing, showsDivider: index < pairings.count - 1 || !approvals.isEmpty)
                }
                ForEach(Array(approvals.enumerated()), id: \.element.id) { index, approval in
                    browserRow(approval, showsDivider: index < approvals.count - 1)
                }
            }
            if !approvals.isEmpty && !MxrRemoteCapability.canApproveBrowserSignIn(own: ownCapabilities) {
                SettingsNote("To approve a browser, this phone needs Read, Send, Triage, and Drafts and summaries. You can still deny it.")
            }
        }

        HomeSectionTitle("Devices")
        if devices.isEmpty {
            SettingsNote("No phones or computers are paired.")
        } else {
            HomeCard {
                ForEach(Array(devices.enumerated()), id: \.element.id) { index, client in
                    clientRow(client, isSelf: isSelf(client, overview), isKey: false, showsDivider: index < devices.count - 1)
                }
            }
        }

        HomeSectionTitle("Access keys")
        MXSecondaryButton("Create access key", glyph: .add) {
            sheet = .createKey
        }
        .disabled(isApplying)
        .accessibilityIdentifier("devices.key.create")
        .padding(.horizontal, MXSpace.pageX)
        .padding(.bottom, MXSpace.s)
        if keys.isEmpty {
            SettingsNote("No access keys. Create one for a script or another app.")
        } else {
            HomeCard {
                ForEach(Array(keys.enumerated()), id: \.element.id) { index, client in
                    clientRow(client, isSelf: isSelf(client, overview), isKey: true, showsDivider: index < keys.count - 1)
                }
            }
        }

        HomeSectionTitle("Passkeys")
        if overview.passkeys.isEmpty {
            SettingsNote("No passkeys. Add one from the web app to sign in without a code.")
        } else {
            HomeCard {
                ForEach(Array(overview.passkeys.enumerated()), id: \.element.id) { index, passkey in
                    passkeyRow(passkey, showsDivider: index < overview.passkeys.count - 1)
                }
            }
        }
    }

    private var computerCommands: some View {
        Group {
            HomeSectionTitle("On your computer")
            HomeCard {
                ForEach(Array(commands.enumerated()), id: \.offset) { index, item in
                    commandRow(item.0, command: item.1, showsDivider: index < commands.count - 1)
                }
            }
            SettingsNote("An access key's secret is shown once, when you create it.")
        }
    }

    private func pairingRow(_ pairing: MxrAdminPairing, showsDivider: Bool) -> some View {
        SettingsRow(
            title: pairing.name.isEmpty ? "New device" : pairing.name,
            detail: ModeText.joined([
                "Asks for \(capabilityNames(pairing.capabilities))",
                "expires \(MXDate.relativeShort(pairing.expiresAt))"
            ]),
            showsDivider: showsDivider
        ) {
            HStack(spacing: MXSpace.xs) {
                actionButton("Deny", tone: .secondary, id: "devices.pairing.\(pairing.request_id).deny", busy: pairing.request_id) {
                    Task { await denyPairing(pairing) }
                }
                actionButton("Approve", tone: .signal, id: "devices.pairing.\(pairing.request_id).approve", busy: pairing.request_id) {
                    Task { await previewPairing(pairing) }
                }
            }
        }
    }

    private func browserRow(_ approval: MxrAdminBrowserApproval, showsDivider: Bool) -> some View {
        SettingsRow(
            title: approval.device_name.isEmpty ? "Browser sign-in" : approval.device_name,
            detail: ModeText.joined([
                "Browser sign-in, code \(approval.code)",
                "expires \(MXDate.relativeShort(approval.expiresAt))"
            ]),
            showsDivider: showsDivider
        ) {
            HStack(spacing: MXSpace.xs) {
                actionButton("Deny", tone: .secondary, id: "devices.browser.\(approval.request_id).deny", busy: approval.request_id) {
                    pendingBrowserDenial = approval
                }
                if MxrRemoteCapability.canApproveBrowserSignIn(own: ownCapabilities) {
                    actionButton("Approve", tone: .signal, id: "devices.browser.\(approval.request_id).approve", busy: approval.request_id) {
                        pendingBrowserApproval = approval
                    }
                }
            }
        }
    }

    private func clientRow(_ client: MxrAdminClient, isSelf: Bool, isKey: Bool, showsDivider: Bool) -> some View {
        SettingsRow(
            title: isSelf ? "\(client.displayName) (this phone)" : client.displayName,
            detail: ModeText.joined([
                capabilityNames(client.capabilities),
                "added \(MXDate.compact(client.createdAt))"
            ]),
            showsDivider: showsDivider
        ) {
            if !isSelf {
                actionButton(isKey ? "Revoke" : "Remove", tone: .danger, id: isKey ? "devices.key.\(client.client_id).revoke" : "devices.client.\(client.client_id).revoke", busy: client.client_id) {
                    Task { await previewRevoke(client, isKey: isKey) }
                }
            }
        }
    }

    private func passkeyRow(_ passkey: MxrAdminPasskey, showsDivider: Bool) -> some View {
        SettingsRow(
            title: passkey.name.isEmpty ? "Passkey" : passkey.name,
            detail: ModeText.joined([
                passkey.backed_up ? "synced" : "this device only",
                passkey.lastUsedAt.map { "last used \(MXDate.relativeShort($0))" } ?? "never used",
                "added \(MXDate.compact(passkey.createdAt))"
            ]),
            showsDivider: showsDivider
        ) {
            actionButton("Remove", tone: .danger, id: "devices.passkey.\(passkey.credential_id).remove", busy: passkey.credential_id) {
                pendingPasskeyRemoval = passkey
            }
        }
    }

    private func actionButton(_ title: String, tone: MXTone, id: String, busy: String, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .buttonStyle(MXQuietButtonStyle(tone: tone))
            .frame(minHeight: MXHit.min)
            .disabled(busyID != nil || isApplying)
            .opacity(busyID == busy ? 0.5 : 1)
            .accessibilityIdentifier(id)
    }

    @ViewBuilder
    private func sheetContent(_ item: ActiveSheet) -> some View {
        switch item {
        case .pairing(let pairing):
            MXProofSheet(
                title: "Approve \(pairing.name.isEmpty ? "this device" : pairing.name)?",
                explanation: "Approve only if the other device shows the same code. It gets the permissions listed here.",
                items: [
                    MXProofItem(id: "code", primary: "Code", trailing: pairing.challenge),
                    MXProofItem(id: "can-do", primary: "Can do", secondary: capabilityNames(pairing.capabilities))
                ],
                applyTitle: "Approve",
                isApplying: isApplying,
                onApply: { Task { await approvePairing(pairing) } },
                onCancel: { sheet = nil }
            )
        case .revoke(let client, let isKey):
            MXProofSheet(
                title: isKey ? "Revoke \(client.displayName)?" : "Remove \(client.displayName)?",
                explanation: isKey
                    ? "Anything that uses this key stops working right away. You cannot undo this."
                    : "This device is signed out right away. To use it again, pair it again.",
                items: [
                    MXProofItem(
                        id: client.client_id,
                        primary: client.displayName,
                        secondary: capabilityNames(client.capabilities),
                        trailing: "added \(MXDate.compact(client.createdAt))"
                    )
                ],
                applyTitle: isKey ? "Revoke key" : "Remove device",
                isApplying: isApplying,
                onApply: { Task { await revoke(client, isKey: isKey) } },
                onCancel: { sheet = nil }
            )
        case .createKey:
            AccessKeyCreateSheet(ownCapabilities: ownCapabilities) {
                Task { await reload() }
            }
        case .permission(let permission):
            PermissionNeededSheet(permission: permission) {
                Task { await reload() }
            }
        }
    }

    private func isSelf(_ client: MxrAdminClient, _ overview: MxrRemoteAdminOverview) -> Bool {
        if let selfID = overview.self_client_id, selfID == client.client_id { return true }
        if let mine = store.credentials?.clientID, mine == client.client_id { return true }
        return false
    }

    private func capabilityNames(_ capabilities: [String]) -> String {
        let names = capabilities.map(MxrRemoteCapability.plainName)
        return names.isEmpty ? "Nothing yet" : names.joined(separator: ", ")
    }

    private func trailing(_ text: String) -> some View {
        Text(text)
            .mxFont(.meta)
            .foregroundStyle(theme.text2)
            .multilineTextAlignment(.trailing)
            .lineLimit(3)
            .textSelection(.enabled)
    }

    private func commandRow(_ title: String, command: String, showsDivider: Bool) -> some View {
        SettingsRow(title: title, detail: command, showsDivider: showsDivider) {
            Button {
                UIPasteboard.general.string = command
                MXHaptics.shared.codeCopied()
                store.settingsToast("Command copied", glyph: .copy)
            } label: {
                MXIcon(.copy, size: .row)
                    .foregroundStyle(theme.signal)
                    .frame(minWidth: MXHit.min, minHeight: MXHit.min)
            }
            .accessibilityLabel("Copy \(command)")
            .accessibilityIdentifier("settings.devices.copy.\(title.lowercased().replacingOccurrences(of: " ", with: "-"))")
        }
    }

    private func reload() async {
        guard canManage else { return }
        if store.isSampleMode {
            load = .loaded(SampleMailboxProvider.remoteAdminOverview())
            return
        }
        if load.value == nil { load = .loading }
        do {
            load = .loaded(try await store.api.fetchRemoteAdminOverview())
            loadPermission = nil
        } catch is CancellationError {
            return
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                loadPermission = needed
                load = .failed(SettingsProblem(error, doing: "load your devices"))
                return
            }
            if load.value == nil {
                load = .failed(SettingsProblem(error, doing: "load your devices"))
            } else {
                MXHaptics.shared.failure()
                store.settingsToast(SettingsProblem(error, doing: "refresh your devices").message, glyph: .warning)
            }
        }
    }

    @discardableResult
    private func perform(_ action: String, success: String, _ work: () async throws -> Void) async -> Bool {
        guard !store.isSampleMode else {
            store.settingsToast("Sample data cannot be changed. Connect your server first.", glyph: .warning)
            return false
        }
        do {
            try await work()
            store.settingsToast(success)
            return true
        } catch {
            fail(error, doing: action)
            return false
        }
    }

    private func fail(_ error: Error, doing action: String) {
        if let needed = MxrPermissionRequired.from(error) {
            sheet = .permission(needed)
            return
        }
        MXHaptics.shared.failure()
        store.settingsToast(SettingsProblem(error, doing: action).message, glyph: .warning)
    }

    private func previewPairing(_ pairing: MxrAdminPairing) async {
        if store.isSampleMode {
            sheet = .pairing(pairing)
            return
        }
        busyID = pairing.request_id
        defer { busyID = nil }
        do {
            let preview = try await store.api.approvePairing(id: pairing.request_id, dryRun: true)
            sheet = .pairing(preview.pairing)
        } catch {
            fail(error, doing: "check this request")
        }
    }

    private func approvePairing(_ pairing: MxrAdminPairing) async {
        isApplying = true
        defer { isApplying = false }
        let name = pairing.name.isEmpty ? "the device" : pairing.name
        let approved = await perform("approve \(name)", success: "Approved \(name)") {
            _ = try await store.api.approvePairing(id: pairing.request_id, dryRun: false)
        }
        guard approved else { return }
        MXHaptics.shared.pairingApproved()
        sheet = nil
        await reload()
    }

    private func denyPairing(_ pairing: MxrAdminPairing) async {
        busyID = pairing.request_id
        defer { busyID = nil }
        let name = pairing.name.isEmpty ? "the device" : pairing.name
        if await perform("deny \(name)", success: "Denied \(name)", {
            try await store.api.rejectPairing(id: pairing.request_id)
        }) {
            await reload()
        }
    }

    private func approveBrowser(_ approval: MxrAdminBrowserApproval) async {
        busyID = approval.request_id
        defer { busyID = nil }
        let approved = await perform("approve this sign-in", success: "Approved sign-in on \(approval.device_name)") {
            _ = try await store.api.approveBrowserSignIn(id: approval.request_id)
        }
        guard approved else { return }
        MXHaptics.shared.pairingApproved()
        await reload()
    }

    private func denyBrowser(_ approval: MxrAdminBrowserApproval) async {
        busyID = approval.request_id
        defer { busyID = nil }
        if await perform("deny this sign-in", success: "Denied sign-in on \(approval.device_name)", {
            try await store.api.rejectBrowserSignIn(id: approval.request_id)
        }) {
            await reload()
        }
    }

    private func previewRevoke(_ client: MxrAdminClient, isKey: Bool) async {
        if store.isSampleMode {
            sheet = .revoke(client, isKey: isKey)
            return
        }
        busyID = client.client_id
        defer { busyID = nil }
        do {
            let preview = try await store.api.revokeRemoteClient(id: client.client_id, dryRun: true)
            sheet = .revoke(preview.client, isKey: isKey)
        } catch {
            fail(error, doing: isKey ? "check this key" : "check this device")
        }
    }

    private func revoke(_ client: MxrAdminClient, isKey: Bool) async {
        isApplying = true
        defer { isApplying = false }
        let done = await perform(
            isKey ? "revoke \(client.displayName)" : "remove \(client.displayName)",
            success: isKey ? "Revoked \(client.displayName)" : "Removed \(client.displayName)"
        ) {
            _ = try await store.api.revokeRemoteClient(id: client.client_id, dryRun: false)
        }
        guard done else { return }
        sheet = nil
        await reload()
    }

    private func removePasskey(_ passkey: MxrAdminPasskey) async {
        busyID = passkey.credential_id
        defer { busyID = nil }
        if await perform("remove this passkey", success: "Removed \(passkey.name.isEmpty ? "the passkey" : passkey.name)", {
            try await store.api.removePasskey(id: passkey.credential_id)
        }) {
            await reload()
        }
    }
}
