import SwiftUI

struct AccessKeyCreateSheet: View {
    let ownCapabilities: [String]
    let onCreated: () -> Void

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var selected: Set<String> = [MxrRemoteCapability.read]
    @State private var isCreating = false
    @State private var problem: String?
    @State private var permission: MxrPermissionRequired?
    @State private var created: MxrCreatedAccessKey?

    private var choices: [String] { MxrRemoteCapability.keyCreationChoices(own: ownCapabilities) }
    private var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var canCreate: Bool { !trimmedName.isEmpty && !isCreating && !store.isSampleMode && choices.contains(MxrRemoteCapability.read) }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.l) {
                    if let created {
                        secret(created)
                    } else {
                        form
                    }
                }
                .padding(MXSpace.pageX)
            }
            .background(theme.inkDesk.ignoresSafeArea())
            .navigationTitle(created == nil ? "New access key" : "Access key created")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if created == nil {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { dismiss() }
                            .foregroundStyle(theme.text2)
                            .disabled(isCreating)
                    }
                    ToolbarItem(placement: .confirmationAction) {
                        Button {
                            Task { await create() }
                        } label: {
                            if isCreating { ProgressView() } else { Text("Create") }
                        }
                        .foregroundStyle(theme.signal)
                        .disabled(!canCreate)
                        .accessibilityIdentifier("devices.key.save")
                    }
                } else {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { finish() }
                            .foregroundStyle(theme.signal)
                            .accessibilityIdentifier("devices.key.done")
                    }
                }
            }
        }
        .presentationDetents([.large])
        .interactiveDismissDisabled(isCreating || created != nil)
        .permissionSheet($permission)
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            SettingsTextField(label: "Name", placeholder: "Backup script", text: $name, identifier: "devices.key.name")
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text("CAN DO")
                    .mxFont(.eyebrow)
                    .foregroundStyle(theme.text3)
                ForEach(choices, id: \.self) { capability in
                    Toggle(isOn: binding(for: capability)) {
                        Text(MxrRemoteCapability.plainName(capability))
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                    }
                    .tint(theme.signal)
                    .disabled(capability == MxrRemoteCapability.read || isCreating)
                    .frame(minHeight: MXHit.min)
                    .accessibilityIdentifier("devices.key.cap.\(capability)")
                }
            }
            Text("Every key can read mail. A key can only do what this phone can do. Only your computer can give a key Manage this computer.")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .fixedSize(horizontal: false, vertical: true)
            if store.isSampleMode {
                Text("Sample data cannot be changed. Connect your server first.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let problem {
                Text(problem)
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .accessibilityIdentifier("devices.key.problem")
            }
        }
    }

    private func secret(_ created: MxrCreatedAccessKey) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            HStack(alignment: .top, spacing: MXSpace.s) {
                MXIcon(.warning, size: .row)
                    .foregroundStyle(theme.signal)
                    .accessibilityHidden(true)
                Text("Copy this key now. It is not shown again. Anyone with it can use your mail with these permissions.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Text(created.access_key)
                .mxFont(.meta, mono: true)
                .foregroundStyle(theme.text1)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .padding(MXSpace.s)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(theme.inkLamp, in: RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
                .accessibilityIdentifier("devices.key.secret")
            MXPrimaryButton("Copy key", glyph: .copy, fullWidth: true) {
                UIPasteboard.general.setItems(
                    [[UIPasteboard.typeAutomatic: created.access_key]],
                    options: [.localOnly: true, .expirationDate: Date().addingTimeInterval(120)]
                )
                MXHaptics.shared.codeCopied()
                store.settingsToast("Key copied. It clears from the clipboard in 2 minutes.", glyph: .copy)
            }
            .accessibilityIdentifier("devices.key.secret.copy")
            SettingsRow(title: created.client.displayName, detail: created.client.capabilities.map(MxrRemoteCapability.plainName).joined(separator: ", "), showsDivider: false)
                .background(theme.inkLamp, in: RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
        }
    }

    private func binding(for capability: String) -> Binding<Bool> {
        Binding(
            get: { capability == MxrRemoteCapability.read || selected.contains(capability) },
            set: { isOn in
                if isOn { selected.insert(capability) } else { selected.remove(capability) }
            }
        )
    }

    private func create() async {
        guard canCreate else { return }
        isCreating = true
        problem = nil
        defer { isCreating = false }
        let capabilities = MxrRemoteCapability.keyCreationRequest(selected: selected, own: ownCapabilities)
        do {
            created = try await store.api.createAccessKey(name: trimmedName, capabilities: capabilities)
            MXHaptics.shared.pairingApproved()
        } catch {
            MXHaptics.shared.failure()
            permission = MxrPermissionRequired.from(error)
            problem = SettingsProblem(error, doing: "create the key").message
        }
    }

    private func finish() {
        created = nil
        dismiss()
        onCreated()
    }
}
