import SwiftUI

struct LanguageModelSettingsView: View {
    struct Snapshot {
        var status: MxrLlmStatus?
        var config: MxrLlmConfig?
        var configProblem: SettingsProblem?
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var load: SettingsLoad<Snapshot> = .loading
    @State private var draft: MxrLlmConfig?
    @State private var contextWindow = ""
    @State private var timeout = ""
    @State private var isSaving = false

    var body: some View {
        SettingsScaffold("Language model") {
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
    }

    @ViewBuilder
    private func content(_ snapshot: Snapshot) -> some View {
        if let status = snapshot.status {
            routes(status)
        }
        if let problem = snapshot.configProblem {
            HomeSectionTitle("Settings")
            SettingsNote(problem.message, tone: .danger)
        } else if draft != nil {
            editor(status: snapshot.status, saved: snapshot.config)
        }
    }

    @ViewBuilder
    private func routes(_ status: MxrLlmStatus) -> some View {
        HomeSectionTitle("Models and routes")
        SettingsNote("What each feature uses right now. When a route stops working, mxr moves to the next one and tries the failed one again later.")
        if status.features.isEmpty {
            SettingsNote("No features use a model yet.")
        } else {
            HomeCard {
                ForEach(Array(status.features.enumerated()), id: \.element.id) { index, feature in
                    featureRow(feature, showsDivider: index < status.features.count - 1)
                }
            }
        }
        if !status.keys.isEmpty {
            HomeSectionTitle("Keys")
            HomeCard {
                ForEach(Array(status.keys.enumerated()), id: \.element.id) { index, key in
                    SettingsRow(title: MxrLlmProviderName.title(key.provider), detail: key.line, showsDivider: index < status.keys.count - 1) {
                        MXLiveDot(tone: key.present ? .ok : .faint)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
        SettingsNote("Keys are stored from the command line on your computer, for example: mxr llm key set anthropic")
    }

    private func featureRow(_ feature: MxrLlmFeatureStatus, showsDivider: Bool) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            HStack(alignment: .firstTextBaseline) {
                Text(feature.title)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                Spacer(minLength: MXSpace.s)
                Text(feature.enabled ? (feature.cloud ? "Cloud" : "Local") : "Off")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
            }
            Text(feature.model)
                .mxFont(.meta)
                .monospaced()
                .foregroundStyle(theme.text2)
                .lineLimit(2)
            let chain = feature.chain
            if chain.isEmpty {
                Text(feature.base_url ?? "Mail host")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .lineLimit(1)
            } else {
                ForEach(Array(chain.enumerated()), id: \.offset) { index, route in
                    HStack(spacing: MXSpace.s) {
                        MXLiveDot(tone: route.isHealthy ? .ok : route.isBroken ? .danger : .faint)
                        Text("\(index + 1). \(routeName(route))")
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .lineLimit(1)
                        Spacer(minLength: MXSpace.xs)
                        Text(route.next ? "Next · \(route.stateLabel)" : route.stateLabel)
                            .mxFont(.meta)
                            .foregroundStyle(route.isBroken ? theme.danger : theme.text3)
                            .lineLimit(2)
                            .multilineTextAlignment(.trailing)
                    }
                }
            }
            if let withheld = feature.fallback_withheld {
                Text(withheld)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let blocked = feature.blocked {
                Text(blocked)
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, MXSpace.l)
        .padding(.vertical, MXSpace.m)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .bottom) {
            if showsDivider { MXHairline().padding(.leading, MXSpace.l) }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("settings.llm.feature.\(feature.feature)")
    }

    private func routeName(_ route: MxrLlmRouteStatus) -> String {
        if let provider = route.provider {
            return route.model.isEmpty ? MxrLlmProviderName.title(provider) : "\(MxrLlmProviderName.title(provider)) \(route.model)"
        }
        if let base = route.base_url, let host = URL(string: base)?.host() {
            return route.model.isEmpty ? host : "\(route.model) at \(host)"
        }
        return route.model
    }

    @ViewBuilder
    private func editor(status: MxrLlmStatus?, saved: MxrLlmConfig?) -> some View {
        let binding = Binding<MxrLlmConfig>(get: { draft ?? MxrLlmConfig(raw: [:]) }, set: { draft = $0 })
        HomeSectionTitle("Summaries and draft assist")
        SettingsNote("mxr stores an environment variable name, not the API key. Leave it empty for Ollama or LM Studio. A model named claude-... ignores the base URL and key variable and uses keys stored with mxr llm key set.")
        HomeCard {
            toggleRow(
                "Turn on model features",
                detail: "Summaries and draft assist use this provider after you save.",
                isOn: binding.enabled,
                identifier: "settings.llm.enabled",
                showsDivider: true
            )
            toggleRow(
                "Allow relationship data with cloud models",
                detail: "Needed before relationship summaries, commitments or voice checks use a non-local endpoint.",
                isOn: binding.allowCloudRelationshipData,
                identifier: "settings.llm.cloudrelationship",
                showsDivider: false
            )
        }
        VStack(alignment: .leading, spacing: MXSpace.l) {
            SettingsTextField(label: "Base URL", placeholder: "http://localhost:11434/v1", text: binding.baseURL, keyboard: .URL, identifier: "settings.llm.baseurl")
            SettingsTextField(label: "Model", placeholder: "qwen2.5:3b-instruct", text: binding.model, identifier: "settings.llm.model")
            SettingsTextField(label: "API key environment variable", placeholder: "OPENAI_API_KEY", text: binding.apiKeyEnv, identifier: "settings.llm.apikeyenv")
            HStack(spacing: MXSpace.m) {
                SettingsTextField(label: "Context window", placeholder: "8192", text: $contextWindow, keyboard: .numberPad, identifier: "settings.llm.contextwindow")
                SettingsTextField(label: "Timeout seconds", placeholder: "30", text: $timeout, keyboard: .numberPad, identifier: "settings.llm.timeout")
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.l)
        HomeSectionTitle("Feature overrides")
        SettingsNote("Leave fields empty to use the settings above.")
        ForEach(MxrLlmOverrideFeature.editable) { feature in
            overrideCard(feature, binding: binding)
        }
        saveBar(status: status, saved: saved)
    }

    private func toggleRow(_ title: String, detail: String, isOn: Binding<Bool>, identifier: String, showsDivider: Bool) -> some View {
        SettingsRow(title: title, detail: detail, showsDivider: showsDivider) {
            Toggle(title, isOn: isOn)
                .labelsHidden()
                .tint(theme.signal)
                .accessibilityIdentifier(identifier)
        }
    }

    private func overrideCard(_ feature: MxrLlmOverrideFeature, binding: Binding<MxrLlmConfig>) -> some View {
        let enabled = binding.wrappedValue.overrideEnabled(feature.key)
        let enabledLabel = enabled == nil ? "Same as above" : (enabled == true ? "On" : "Off")
        return VStack(alignment: .leading, spacing: MXSpace.m) {
            HStack {
                Text(feature.title)
                    .mxFont(.bodyStrong)
                    .foregroundStyle(theme.text1)
                Spacer()
                Menu {
                    Button("Same as above") { binding.wrappedValue.setOverride(feature.key, field: "enabled", value: .null) }
                    Button("On") { binding.wrappedValue.setOverride(feature.key, field: "enabled", value: .bool(true)) }
                    Button("Off") { binding.wrappedValue.setOverride(feature.key, field: "enabled", value: .bool(false)) }
                } label: {
                    HStack(spacing: MXSpace.xs) {
                        Text(enabledLabel)
                        MXIcon(.chevronDown, size: .meta)
                    }
                    .mxFont(.control)
                    .foregroundStyle(theme.signal)
                    .frame(minHeight: MXHit.min)
                }
                .accessibilityLabel("\(feature.title) on or off")
                .accessibilityValue(enabledLabel)
                .accessibilityIdentifier("settings.llm.override.\(feature.key).enabled")
            }
            SettingsTextField(
                label: "Model",
                placeholder: "Same as above",
                text: Binding(
                    get: { binding.wrappedValue.overrideString(feature.key, "model") },
                    set: { binding.wrappedValue.setOverride(feature.key, field: "model", value: .string($0)) }
                ),
                identifier: "settings.llm.override.\(feature.key).model"
            )
            SettingsTextField(
                label: "Base URL",
                placeholder: "Same as above",
                text: Binding(
                    get: { binding.wrappedValue.overrideString(feature.key, "base_url") },
                    set: { binding.wrappedValue.setOverride(feature.key, field: "base_url", value: .string($0)) }
                ),
                keyboard: .URL,
                identifier: "settings.llm.override.\(feature.key).baseurl"
            )
        }
        .padding(MXSpace.l)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                .fill(theme.inkLamp)
        )
        .padding(.horizontal, MXSpace.pageX)
        .padding(.bottom, MXSpace.m)
    }

    private func saveBar(status: MxrLlmStatus?, saved: MxrLlmConfig?) -> some View {
        let candidate = withNumbers(draft)
        let problem = numbersProblem ?? candidate?.problem
        let changed = candidate != saved
        return VStack(alignment: .leading, spacing: MXSpace.s) {
            if let status {
                Text(status.keyLine)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
            }
            if let problem {
                Text(problem)
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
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
            .disabled(problem != nil || !changed || isSaving)
            .accessibilityIdentifier("settings.llm.save")
            if changed {
                Button("Discard changes") { resetDraft(saved) }
                    .buttonStyle(MXQuietButtonStyle(tone: .secondary))
                    .disabled(isSaving)
                    .accessibilityIdentifier("settings.llm.discard")
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.m)
    }

    private var numbersProblem: String? {
        if Int64(contextWindow.trimmingCharacters(in: .whitespaces)) == nil { return "The context window must be a whole number." }
        if Int64(timeout.trimmingCharacters(in: .whitespaces)) == nil { return "The timeout must be a whole number of seconds." }
        return nil
    }

    private func withNumbers(_ config: MxrLlmConfig?) -> MxrLlmConfig? {
        guard var config else { return nil }
        if let value = Int64(contextWindow.trimmingCharacters(in: .whitespaces)) { config.contextWindow = value }
        if let value = Int64(timeout.trimmingCharacters(in: .whitespaces)) { config.requestTimeoutSecs = value }
        return config
    }

    private func resetDraft(_ config: MxrLlmConfig?) {
        draft = config
        contextWindow = config.map { String($0.contextWindow) } ?? ""
        timeout = config.map { String($0.requestTimeoutSecs) } ?? ""
    }

    private func reload() async {
        if store.isSampleMode {
            let config = SampleSettingsProvider.llmConfig()
            load = .loaded(Snapshot(status: SampleSettingsProvider.llmStatus(), config: config))
            resetDraft(config)
            return
        }
        if load.value == nil { load = .loading }
        let api = store.api
        var status: MxrLlmStatus?
        var statusError: Error?
        do {
            status = try await api.fetchLlmStatus()
        } catch {
            statusError = error
        }
        do {
            let config = try await api.fetchLlmConfig()
            load = .loaded(Snapshot(status: status, config: config))
            resetDraft(config)
        } catch {
            if let statusError {
                load = .failed(SettingsProblem(statusError, doing: "load language model settings"))
            } else {
                load = .loaded(Snapshot(status: status, config: nil, configProblem: SettingsProblem(error, doing: "load the editable settings")))
            }
        }
    }

    private func save() async {
        guard let candidate = withNumbers(draft), candidate.problem == nil else { return }
        isSaving = true
        defer { isSaving = false }
        let saved = await store.settingsChange(doing: "save language model settings", success: "Language model settings saved") {
            let result = try await store.api.saveLlmConfig(candidate)
            resetDraft(result)
        }
        if saved { await reload() }
    }
}
