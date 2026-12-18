import SwiftUI

struct VoiceSettingsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var accounts: SettingsLoad<[MxrAccountDetail]> = .loading
    @State private var accountID: String?
    @State private var profile: SettingsLoad<MxrVoiceProfile?> = .loading
    @State private var isRebuilding = false

    var body: some View {
        SettingsScaffold("Voice") {
            SettingsNote("mxr learns how you write from your sent mail. Drafts it writes for you follow this profile.")
                .padding(.top, MXSpace.s)
            switch accounts {
            case .loading:
                SettingsLoadingView(rows: 3)
            case .failed(let problem):
                SettingsProblemView(problem: problem) { Task { await reloadAccounts() } }
            case .loaded(let list):
                if list.isEmpty {
                    MXEmptyState(title: "No accounts yet.", next: "Add an account under Accounts. A voice profile needs about 20 sent messages.")
                } else {
                    accountPicker(list)
                    profileSection
                }
            }
        }
        .refreshable { await reloadAccounts() }
        .task { await reloadAccounts() }
        .task(id: accountID) { await reloadProfile() }
    }

    private func accountPicker(_ list: [MxrAccountDetail]) -> some View {
        let selected = list.first { $0.account_id == accountID }
        return VStack(alignment: .leading, spacing: 0) {
            HomeSectionTitle("Account")
            HomeCard {
                SettingsRow(title: selected?.displayName ?? "Choose an account", detail: "Each account has its own voice profile.", showsDivider: false) {
                    Menu {
                        ForEach(list) { account in
                            Button {
                                accountID = account.account_id
                            } label: {
                                if account.account_id == accountID {
                                    Label(account.displayName, systemImage: MXGlyph.check.systemName)
                                } else {
                                    Text(account.displayName)
                                }
                            }
                        }
                    } label: {
                        Text("Change")
                            .mxFont(.control)
                            .foregroundStyle(theme.signal)
                            .frame(minHeight: MXHit.min)
                    }
                    .disabled(list.count < 2)
                    .accessibilityIdentifier("settings.voice.account")
                }
            }
        }
    }

    @ViewBuilder
    private var profileSection: some View {
        HomeSectionTitle("Profile")
        switch profile {
        case .loading:
            SettingsLoadingView(rows: 3)
        case .failed(let problem):
            SettingsProblemView(problem: SettingsProblem(title: "No voice profile yet.", detail: "\(problem.detail) A profile needs about 20 sent messages. Rebuild once you have them.", raw: problem.raw)) {
                Task { await reloadProfile() }
            }
            rebuildButton
        case .loaded(let value):
            if let value {
                facts(value)
            } else {
                SettingsNote("No voice profile yet. A profile needs about 20 sent messages. Rebuild once you have them.")
            }
            rebuildButton
        }
    }

    private func facts(_ profile: MxrVoiceProfile) -> some View {
        let rows: [(String, String)] = [
            ("Formality", MxrVoiceProfile.formality(profile.formality_score)),
            ("Sentence length", String(format: "%.1f words", profile.avg_sentence_len))
        ] + profile.register_modes.map { mode in
            (mode.register.prefix(1).uppercased() + mode.register.dropFirst(), "\(MxrVoiceProfile.formality(mode.formality_score)), \(String(format: "%.1f", mode.avg_sentence_len)) words")
        }
        return VStack(alignment: .leading, spacing: 0) {
            HomeCard {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    SettingsRow(title: row.0, showsDivider: index < rows.count - 1) {
                        Text(row.1)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .multilineTextAlignment(.trailing)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            SettingsNote(builtLine(profile))
        }
        .accessibilityIdentifier("settings.voice.profile")
    }

    private func builtLine(_ profile: MxrVoiceProfile) -> String {
        let count = "\(profile.msg_count_used) sent message\(profile.msg_count_used == 1 ? "" : "s")"
        guard let at = profile.computed_at else { return "Built from \(count)." }
        return "Built \(at.formatted(.relative(presentation: .named))) from \(count)."
    }

    private var rebuildButton: some View {
        Button {
            Task { await rebuild() }
        } label: {
            HStack(spacing: MXSpace.s) {
                if isRebuilding { ProgressView().tint(theme.text1) }
                Text(isRebuilding ? "Rebuilding" : "Rebuild")
            }
        }
        .buttonStyle(MXSecondaryButtonStyle(fullWidth: true))
        .disabled(accountID == nil || isRebuilding)
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.m)
        .accessibilityIdentifier("settings.voice.rebuild")
    }

    private func reloadAccounts() async {
        do {
            let list = try await store.reloadAccountDetails()
            accounts = .loaded(list)
            if accountID == nil || !list.contains(where: { $0.account_id == accountID }) {
                accountID = (list.first { $0.is_default } ?? list.first)?.account_id
            } else {
                await reloadProfile()
            }
        } catch {
            accounts = .failed(SettingsProblem(error, doing: "load accounts"))
        }
    }

    private func reloadProfile() async {
        guard let accountID else { return }
        if store.isSampleMode {
            profile = .loaded(SampleSettingsProvider.voice(accountID: accountID))
            return
        }
        if profile.value == nil { profile = .loading }
        do {
            let fetched = try await store.api.fetchVoiceProfile(accountID: accountID)
            profile = .loaded(fetched)
        } catch {
            profile = .failed(SettingsProblem(error, doing: "load the voice profile"))
        }
    }

    private func rebuild() async {
        guard let accountID else { return }
        isRebuilding = true
        defer { isRebuilding = false }
        var rebuilt: MxrVoiceProfile?
        let saved = await store.settingsChange(doing: "rebuild the voice profile", success: "Voice profile rebuilt") {
            rebuilt = try await store.api.rebuildVoiceProfile(accountID: accountID)
        }
        if saved { profile = .loaded(rebuilt) }
    }
}
