import SwiftUI

struct SoundSettingsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var load: SettingsLoad<MxrChimeSettings> = .loading
    @State private var volume: Double = 0.5
    @State private var isSaving = false

    var body: some View {
        SettingsScaffold("Sound") {
            SettingsNote("Short, soft tones in the web app and the terminal app on your computer. This phone does not play them.")
                .padding(.top, MXSpace.s)
            switch load {
            case .loading:
                SettingsLoadingView(rows: 3)
            case .failed(let problem):
                SettingsProblemView(problem: problem) { Task { await reload() } }
            case .loaded(let settings):
                content(settings)
            }
        }
        .refreshable { await reload() }
        .task { await reload() }
    }

    @ViewBuilder
    private func content(_ settings: MxrChimeSettings) -> some View {
        HomeSectionTitle("Sound")
        HomeCard {
            SettingsRow(title: "Play sounds", detail: "Never for moving around, never in a background tab.", showsDivider: settings.enabled) {
                Toggle("Play sounds", isOn: Binding(
                    get: { settings.enabled },
                    set: { value in Task { await apply(MxrChimePatch(enabled: value)) { $0.enabled = value } } }
                ))
                .labelsHidden()
                .tint(theme.signal)
                .disabled(isSaving)
                .accessibilityIdentifier("settings.sound.enabled")
            }
            if settings.enabled {
                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    HStack {
                        Text("Volume")
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                        Spacer()
                        Text("\(Int((volume * 100).rounded()))%")
                            .mxFont(.meta)
                            .monospacedDigit()
                            .foregroundStyle(theme.text2)
                    }
                    Slider(value: $volume, in: 0...1, step: 0.05) { editing in
                        guard !editing, abs(volume - settings.volume) > 0.001 else { return }
                        let value = volume
                        Task { await apply(MxrChimePatch(volume: value)) { $0.volume = value } }
                    }
                    .tint(theme.signal)
                    .accessibilityLabel("Volume")
                    .accessibilityIdentifier("settings.sound.volume")
                }
                .padding(.horizontal, MXSpace.l)
                .padding(.vertical, MXSpace.m)
            }
        }
        if settings.enabled {
            HomeSectionTitle("Sounds")
            HomeCard {
                ForEach(Array(MxrChimeEvent.allCases.enumerated()), id: \.element) { index, event in
                    let current = settings.sound(for: event)
                    let title = MxrChimeSettings.sounds.first { $0.value == current }?.title ?? current
                    SettingsRow(title: event.title, detail: event.detail, showsDivider: index < MxrChimeEvent.allCases.count - 1) {
                        Menu {
                            ForEach(MxrChimeSettings.sounds, id: \.value) { sound in
                                Button {
                                    Task { await apply(.sound(sound.value, for: event)) { $0.setSound(sound.value, for: event) } }
                                } label: {
                                    if sound.value == current {
                                        Label(sound.title, systemImage: MXGlyph.check.systemName)
                                    } else {
                                        Text(sound.title)
                                    }
                                }
                            }
                        } label: {
                            HStack(spacing: MXSpace.xs) {
                                Text(title)
                                MXIcon(.chevronDown, size: .meta)
                            }
                            .mxFont(.control)
                            .foregroundStyle(theme.signal)
                            .frame(minHeight: MXHit.min)
                        }
                        .disabled(isSaving)
                        .accessibilityLabel("\(event.title) sound")
                        .accessibilityValue(title)
                        .accessibilityIdentifier("settings.sound.\(event.rawValue)")
                    }
                }
            }
        }
    }

    private func reload() async {
        if store.isSampleMode {
            let settings = SampleSettingsProvider.chimes()
            load = .loaded(settings)
            volume = settings.volume
            return
        }
        if load.value == nil { load = .loading }
        do {
            let settings = try await store.api.fetchChimeSettings()
            load = .loaded(settings)
            volume = settings.volume
        } catch {
            load = .failed(SettingsProblem(error, doing: "load the sound setting"))
        }
    }

    private func apply(_ patch: MxrChimePatch, optimistic change: (inout MxrChimeSettings) -> Void) async {
        guard let previous = load.value else { return }
        var next = previous
        change(&next)
        load = .loaded(next)
        isSaving = true
        defer { isSaving = false }
        var confirmed: MxrChimeSettings?
        let saved = await store.settingsChange(doing: "save the sound setting") {
            confirmed = try await store.api.patchChimeSettings(patch)
        }
        if saved, let confirmed {
            load = .loaded(confirmed)
            volume = confirmed.volume
        } else {
            load = .loaded(previous)
            volume = previous.volume
        }
    }
}
