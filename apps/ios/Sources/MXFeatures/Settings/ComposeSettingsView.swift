import SwiftUI

struct ComposeSettingsView: View {
    struct Snapshot {
        var models: MxrModelChoices?
        var config: MxrLlmConfig?
        var accounts: [MxrAccountDetail]
        var signatures: [MxrSignature]
        var defaults: [MxrSignatureDefault]
    }

    enum Editing: Identifiable {
        case new
        case existing(MxrSignature)

        var id: String {
            switch self {
            case .new: "new"
            case .existing(let signature): signature.name
            }
        }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var load: SettingsLoad<Snapshot> = .loading
    @State private var editing: Editing?
    @State private var pendingDelete: MxrSignature?
    @State private var busy = false

    var body: some View {
        SettingsScaffold("Compose and signatures") {
            switch load {
            case .loading:
                SettingsLoadingView()
            case .failed(let problem):
                SettingsProblemView(problem: problem) { Task { await reload() } }
            case .loaded(let snapshot):
                content(snapshot)
            }
        }
        .refreshable { await reload() }
        .task { await reload() }
        .sheet(item: $editing) { item in
            editor(item)
        }
        .confirmationDialog(
            "Delete the \(pendingDelete?.name ?? "") signature?",
            isPresented: Binding(get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }),
            titleVisibility: .visible,
            presenting: pendingDelete
        ) { signature in
            Button("Delete signature", role: .destructive) {
                Task { await delete(signature) }
            }
            .accessibilityIdentifier("settings.compose.signature.delete.confirm")
        } message: { _ in
            Text("Accounts that use it as a default stop adding a signature.")
        }
    }

    @ViewBuilder
    private func content(_ snapshot: Snapshot) -> some View {
        draftWith(snapshot)
        defaultAccount(snapshot)
        signatureDefaults(snapshot)
        signatures(snapshot)
    }

    @ViewBuilder
    private func draftWith(_ snapshot: Snapshot) -> some View {
        if let models = snapshot.models, let config = snapshot.config, !models.choices.isEmpty {
            HomeSectionTitle("Draft with")
            HomeCard {
                choiceRow(title: "Default", detail: "Use the server's setting.", selected: config.composeModel.isEmpty, enabled: true, showsDivider: true) {
                    Task { await setComposeChoice("", config: config) }
                }
                .accessibilityIdentifier("settings.compose.draftwith.default")
                ForEach(Array(models.choices.enumerated()), id: \.element.id) { index, choice in
                    choiceRow(
                        title: choice.label,
                        detail: choice.available ? (choice.cloud ? "Runs in the cloud." : "Runs on your computer.") : (choice.unavailable_reason ?? "Not available."),
                        selected: config.composeModel == choice.id,
                        enabled: choice.available,
                        showsDivider: index < models.choices.count - 1
                    ) {
                        Task { await setComposeChoice(choice.id, config: config) }
                    }
                    .accessibilityIdentifier("settings.compose.draftwith.\(choice.id)")
                }
            }
            SettingsNote("Used when you ask mxr to draft or rewrite a message.")
        }
    }

    private func choiceRow(title: String, detail: String?, selected: Bool, enabled: Bool, showsDivider: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            SettingsRow(title: title, detail: detail, showsDivider: showsDivider) {
                if selected {
                    MXIcon(.check, size: .row)
                        .foregroundStyle(theme.signal)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .disabled(!enabled || busy)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    @ViewBuilder
    private func defaultAccount(_ snapshot: Snapshot) -> some View {
        let accounts = snapshot.accounts.filter { $0.enabled }
        if accounts.count > 1 {
            HomeSectionTitle("Send new mail from")
            HomeCard {
                ForEach(Array(accounts.enumerated()), id: \.element.account_id) { index, account in
                    choiceRow(
                        title: account.displayName,
                        detail: account.email,
                        selected: account.is_default,
                        enabled: account.key != nil,
                        showsDivider: index < accounts.count - 1
                    ) {
                        Task { await makeDefault(account) }
                    }
                    .accessibilityIdentifier("settings.compose.default.\(account.configKey)")
                }
            }
        }
    }

    private func signatureDefaults(_ snapshot: Snapshot) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HomeSectionTitle("Add a signature to")
            HomeCard {
                ForEach(Array(MxrSignatureKind.allCases.enumerated()), id: \.element) { index, kind in
                    let current = snapshot.defaults.first { $0.kind == kind.rawValue && $0.isGeneral }
                    SettingsRow(title: kind.title, detail: current?.signature.name ?? "No signature", showsDivider: index < MxrSignatureKind.allCases.count - 1) {
                        Menu {
                            ForEach(snapshot.signatures) { signature in
                                Button(signature.name) {
                                    Task { await setDefault(signature.name, kind: kind) }
                                }
                            }
                            if current != nil {
                                Divider()
                                Button("No signature", role: .destructive) {
                                    Task { await clearDefault(kind) }
                                }
                            }
                        } label: {
                            Text("Change")
                                .mxFont(.control)
                                .foregroundStyle(theme.signal)
                                .frame(minHeight: MXHit.min)
                        }
                        .disabled(snapshot.signatures.isEmpty || busy)
                        .accessibilityIdentifier("settings.compose.signature.default.\(kind.rawValue)")
                    }
                }
            }
            SettingsNote("Each account can override these on its own page under Accounts.")
        }
    }

    @ViewBuilder
    private func signatures(_ snapshot: Snapshot) -> some View {
        HomeSectionTitle("Signatures")
        if snapshot.signatures.isEmpty {
            SettingsNote("No signatures yet. Add one to sign new mail and replies.")
        } else {
            HomeCard {
                ForEach(Array(snapshot.signatures.enumerated()), id: \.element.id) { index, signature in
                    SettingsRow(title: signature.name, detail: preview(signature.body), showsDivider: index < snapshot.signatures.count - 1) {
                        Menu {
                            Button("Edit") { editing = .existing(signature) }
                            Button("Delete", role: .destructive) { pendingDelete = signature }
                        } label: {
                            MXIcon(.more, size: .row)
                                .foregroundStyle(theme.text2)
                                .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                        }
                        .accessibilityLabel("Actions for \(signature.name)")
                        .accessibilityIdentifier("settings.compose.signature.menu.\(signature.name)")
                    }
                    .contentShape(Rectangle())
                    .onTapGesture { editing = .existing(signature) }
                }
            }
        }
        MXSecondaryButton("Add signature", glyph: .add, fullWidth: true) { editing = .new }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.m)
            .accessibilityIdentifier("settings.compose.signature.add")
    }

    private func preview(_ body: String) -> String {
        let line = body.split(whereSeparator: \.isNewline).map(String.init).joined(separator: " ")
        return line.count > 80 ? String(line.prefix(80)) + "..." : line
    }

    private func editor(_ item: Editing) -> some View {
        let existingNames = Set(load.value?.signatures.map(\.name) ?? [])
        let initial: SettingsTextEditorSheet.Draft
        let isNew: Bool
        switch item {
        case .new:
            initial = .init(name: "", body: "")
            isNew = true
        case .existing(let signature):
            initial = .init(name: signature.name, body: signature.body)
            isNew = false
        }
        return SettingsTextEditorSheet(
            title: isNew ? "New signature" : "Edit signature",
            nameLabel: "Name",
            namePlaceholder: "work",
            bodyLabel: "Signature",
            bodyPlaceholder: "Best,\nYour name",
            initial: initial,
            isRenamable: isNew,
            identifier: "settings.compose.signature.editor",
            validate: { draft in
                let name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
                if name.isEmpty { return "Give the signature a name." }
                if name.contains("/") { return "Names cannot contain /." }
                if isNew && existingNames.contains(name) { return "A signature with this name exists. Edit it instead." }
                if draft.body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "Write the signature text." }
                return nil
            },
            save: { draft, onPermission in
                let name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
                let saved = await store.settingsChange(doing: "save the signature", success: "Signature saved", onPermission: onPermission) {
                    try await store.api.saveSignature(name: name, body: draft.body)
                }
                if saved { await reload() }
                return saved
            }
        )
    }

    private func reload() async {
        if store.isSampleMode {
            load = .loaded(Snapshot(
                models: SampleSettingsProvider.composeModels(),
                config: SampleSettingsProvider.llmConfig(),
                accounts: SampleSettingsProvider.accounts(),
                signatures: SampleSettingsProvider.signatures(),
                defaults: SampleSettingsProvider.signatureDefaults()
            ))
            return
        }
        if load.value == nil { load = .loading }
        do {
            let api = store.api
            let signatures = try await api.fetchSignatures()
            let defaults = try await api.fetchSignatureDefaults()
            let accounts = (try? await store.reloadAccountDetails()) ?? []
            let models = try? await api.fetchComposeModels()
            let config = try? await api.fetchLlmConfig()
            load = .loaded(Snapshot(models: models, config: config, accounts: accounts, signatures: signatures, defaults: defaults))
        } catch {
            load = .failed(SettingsProblem(error, doing: "load compose settings"))
        }
    }

    private func setComposeChoice(_ id: String, config: MxrLlmConfig) async {
        guard config.composeModel != id else { return }
        busy = true
        defer { busy = false }
        var next = config
        next.composeModel = id
        let saved = await store.settingsChange(doing: "change the drafting choice", success: "Drafting choice saved") {
            _ = try await store.api.saveLlmConfig(next)
        }
        if saved { await reload() }
    }

    private func makeDefault(_ account: MxrAccountDetail) async {
        guard !account.is_default, let key = account.key else { return }
        busy = true
        defer { busy = false }
        let saved = await store.settingsChange(doing: "change the default account", success: "\(account.displayName) is now the default") {
            let result = try await store.api.setDefaultAccount(key: key)
            if !result.ok {
                throw SettingsProblem(title: "Could not change the default account.", detail: result.summary)
            }
        }
        if saved { await reload() }
    }

    private func setDefault(_ name: String, kind: MxrSignatureKind) async {
        busy = true
        defer { busy = false }
        let saved = await store.settingsChange(doing: "change the signature", success: "\(kind.title) now use \(name)") {
            try await store.api.setSignatureDefault(name: name, kind: kind, accountID: nil)
        }
        if saved { await reload() }
    }

    private func clearDefault(_ kind: MxrSignatureKind) async {
        busy = true
        defer { busy = false }
        let saved = await store.settingsChange(doing: "change the signature", success: "\(kind.title) have no signature") {
            try await store.api.clearSignatureDefault(kind: kind, accountID: nil)
        }
        if saved { await reload() }
    }

    private func delete(_ signature: MxrSignature) async {
        pendingDelete = nil
        let saved = await store.settingsChange(doing: "delete the signature", success: "Signature deleted") {
            try await store.api.deleteSignature(name: signature.name)
        }
        if saved { await reload() }
    }
}
