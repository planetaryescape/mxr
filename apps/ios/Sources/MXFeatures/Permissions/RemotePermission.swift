import SwiftUI

extension MxrPermissionRequired {
    static func from(_ error: Error) -> MxrPermissionRequired? {
        if case MxrAPIError.permissionRequired(let permission) = error { return permission }
        return nil
    }
}

extension AppStore {
    @discardableResult
    func askForPermission(ifNeededBy error: Error) -> Bool {
        guard let needed = MxrPermissionRequired.from(error) else { return false }
        MXHaptics.shared.failure()
        permissionPrompt = needed
        return true
    }

    func permissionNeeded(_ capability: String) -> MxrPermissionRequired {
        MxrPermissionRequired(
            capability: capability,
            grantCommand: MxrRemoteCapability.grantCommand(clientID: credentials?.clientID, capability: capability),
            message: "This phone does not have \(MxrRemoteCapability.plainName(capability))."
        )
    }

    func refreshRemoteGrants() async throws {
        guard !isSampleMode, let current = credentials else { return }
        let ready = try await api.fetchRemoteReady()
        var updated = current.updatingWorkspace(
            id: ready.workspace.workspace_id,
            generation: ready.workspace.recovery_generation,
            capabilities: ready.capabilities
        )
        if updated.clientID == nil, !ready.client_id.isEmpty {
            updated = MxrCredentials(
                serverURL: updated.serverURL,
                accessToken: updated.accessToken,
                deviceName: updated.deviceName,
                clientID: ready.client_id,
                cleanupSecret: updated.cleanupSecret,
                workspaceID: updated.workspaceID,
                recoveryGeneration: updated.recoveryGeneration,
                capabilities: updated.capabilities,
                isSampleMode: updated.isSampleMode
            )
        }
        await api.updateCredentials(updated)
        try keychain.save(updated)
        credentials = updated
    }
}

struct PermissionNeededView: View {
    let permission: MxrPermissionRequired
    let onGranted: () -> Void

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var isChecking = false
    @State private var checkResult: String?

    private var command: String {
        permission.command(clientID: store.credentials?.clientID)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text("This phone does not have permission.")
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)
                Text("Grant \(permission.plainName) on your computer:")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
            }
            .accessibilityElement(children: .combine)

            HStack(alignment: .center, spacing: MXSpace.s) {
                Text(command)
                    .mxFont(.meta, mono: true)
                    .foregroundStyle(theme.text1)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button {
                    UIPasteboard.general.string = command
                    MXHaptics.shared.codeCopied()
                    store.settingsToast("Command copied", glyph: .copy)
                } label: {
                    MXIcon(.copy, size: .row)
                        .foregroundStyle(theme.signal)
                        .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                }
                .accessibilityLabel("Copy command")
                .accessibilityIdentifier("permission.grant.copy")
            }
            .padding(MXSpace.s)
            .background(theme.inkLamp, in: RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))

            Text("Then come back and check again. Everything else on this phone still works.")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .fixedSize(horizontal: false, vertical: true)

            Button {
                Task { await recheck() }
            } label: {
                HStack(spacing: MXSpace.xs) {
                    if isChecking {
                        ProgressView()
                    } else {
                        MXIcon(.retry, size: .row)
                    }
                    Text("Check again")
                }
            }
            .buttonStyle(MXSecondaryButtonStyle(fullWidth: false))
            .disabled(isChecking)
            .accessibilityIdentifier("permission.recheck")

            if let checkResult {
                Text(checkResult)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("permission.recheck.result")
            }
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
    }

    private func recheck() async {
        isChecking = true
        defer { isChecking = false }
        do {
            try await store.refreshRemoteGrants()
            if store.credentials?.capabilities.contains(permission.capability) == true || store.isSampleMode {
                checkResult = nil
                MXHaptics.shared.pairingApproved()
                store.settingsToast("\(permission.plainName) is on for this phone")
                onGranted()
            } else {
                checkResult = "This phone still does not have \(permission.plainName). Run the command on your computer, then check again."
            }
        } catch MxrAPIError.unreachable {
            checkResult = "Could not reach your server. Check your connection, then try again."
        } catch {
            checkResult = SettingsProblem(error, doing: "check this phone's permissions").message
        }
    }
}

struct PermissionNeededSheet: View {
    let permission: MxrPermissionRequired
    let onGranted: () -> Void

    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
                PermissionNeededView(permission: permission) {
                    dismiss()
                    onGranted()
                }
                .padding(MXSpace.pageX)
            }
            .background(theme.inkDesk.ignoresSafeArea())
            .navigationTitle("Permission")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                        .foregroundStyle(theme.text2)
                        .accessibilityIdentifier("permission.close")
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}

extension View {
    func permissionSheet(_ permission: Binding<MxrPermissionRequired?>, onGranted: @escaping () -> Void = {}) -> some View {
        sheet(item: permission) { item in
            PermissionNeededSheet(permission: item, onGranted: onGranted)
        }
    }
}
