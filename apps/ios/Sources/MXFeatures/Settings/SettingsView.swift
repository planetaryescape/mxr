import SwiftUI
import UIKit

public struct SettingsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var showSignOutProof: Bool = false

    public init() {}

    public var body: some View {
        @Bindable var bindableStore = store

        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                MXSectionHeader("Appearance")

                VStack(alignment: .leading, spacing: MXSpace.m) {
                    HStack(spacing: MXSpace.m) {
                        ForEach(MXThemeID.allCases, id: \.self) { id in
                            themeSwatch(id)
                        }
                    }

                    Toggle(isOn: Binding(
                        get: { store.themeMode == .system },
                        set: { on in store.themeModeRaw = on ? MXThemeMode.system.rawValue : MXThemeMode.midnight.rawValue }
                    )) {
                        Text("Match system appearance")
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                    }
                    .tint(theme.signal)

                    VStack(alignment: .leading, spacing: MXSpace.xs) {
                        Text("Density")
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                        MXSegmentedControl(
                            selection: $bindableStore.densityRaw,
                            segments: [
                                MXSegment(MXDensity.compact.rawValue, title: "Compact"),
                                MXSegment(MXDensity.regular.rawValue, title: "Regular"),
                                MXSegment(MXDensity.comfortable.rawValue, title: "Comfortable")
                            ]
                        )
                    }

                    Toggle("Show snippet in Inbox", isOn: $bindableStore.showInboxSnippet)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .tint(theme.signal)

                    HStack {
                        Text("App icon")
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                        Spacer()
                        HStack(spacing: MXSpace.s) {
                            iconChoice("Midnight", name: nil)
                            iconChoice("Paper", name: "AppIconPaper")
                            iconChoice("Eclipse", name: "AppIconEclipse")
                        }
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)

                MXHairline()
                MXSectionHeader("Reading")

                VStack(alignment: .leading, spacing: MXSpace.m) {
                    Stepper(value: $bindableStore.readerFontOffset, in: -2...4) {
                        HStack {
                            Text("Reader text size")
                                .mxFont(.body)
                                .foregroundStyle(theme.text1)
                            Spacer()
                            Text(store.readerFontOffset == 0 ? "Default" : String(format: "%+d pt", store.readerFontOffset))
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                        }
                    }

                    pickerRow(title: "HTML mail", selection: $bindableStore.htmlDefaultRaw, options: HTMLDefaultChoice.allCases.map { ($0.rawValue, $0.title) })
                    pickerRow(title: "Load remote images", selection: $bindableStore.remoteImagePolicyRaw, options: RemoteImagePolicy.allCases.map { ($0.rawValue, $0.title) })
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)

                MXHairline()
                MXSectionHeader("Triage and compose")

                VStack(alignment: .leading, spacing: MXSpace.m) {
                    pickerRow(title: "After an action", selection: $bindableStore.afterActionRaw, options: AfterActionChoice.allCases.map { ($0.rawValue, $0.title) })
                    pickerRow(title: "Fourth tab", selection: $bindableStore.fourthTabRaw, options: FourthTabChoice.allCases.map { ($0.rawValue, $0.title) })

                    HStack {
                        Text("Undo send window")
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                        Spacer()
                        Picker("Undo send window", selection: $bindableStore.undoSendSeconds) {
                            Text("Off").tag(0)
                            Text("5 s").tag(5)
                            Text("10 s").tag(10)
                            Text("30 s").tag(30)
                        }
                        .tint(theme.signal)
                    }

                    Toggle("Haptics", isOn: $bindableStore.hapticsEnabled)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .tint(theme.signal)
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)

                MXHairline()
                MXSectionHeader("Server")

                VStack(alignment: .leading, spacing: MXSpace.s) {
                    keyValueRow("Server", store.credentials?.serverURL ?? "Not connected")
                    keyValueRow("Phone", store.credentials?.deviceName ?? UIDevice.current.name)
                    keyValueRow("Workspace", store.credentials?.workspaceID ?? "Pending")
                    keyValueRow("Capabilities", (store.credentials?.capabilities ?? []).joined(separator: ", "))
                    keyValueRow("Event stream", store.isSSEConnected ? "Connected" : "Reconnecting")

                    MXDestructiveButton("Sign out of this server") {
                        showSignOutProof = true
                    }
                    .padding(.top, MXSpace.s)
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)

                MXHairline()
                MXSectionHeader("About")

                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "1.0.0"
                    let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
                    keyValueRow("Version", "\(version) (\(build))")
                    keyValueRow("Font", "Recursive (SIL OFL)")
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)
            }
            .padding(.bottom, 80)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationTitle("Settings")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .sheet(isPresented: $showSignOutProof) {
            MXProofSheet(
                title: "Sign out of this server?",
                explanation: "This removes cached mail and credentials from this phone and asks the server to forget this registration.",
                items: [
                    MXProofItem(id: "server", primary: store.credentials?.serverURL ?? "Server", secondary: "Deregister this phone"),
                    MXProofItem(id: "cache", primary: "Local SQLite cache", secondary: "Cleared from this device")
                ],
                applyTitle: "Sign out",
                onApply: {
                    showSignOutProof = false
                    Task { await store.signOut() }
                },
                onCancel: {
                    showSignOutProof = false
                }
            )
        }
    }

    private func themeSwatch(_ id: MXThemeID) -> some View {
        let preview = id.theme
        let selected = store.themeModeRaw == id.rawValue
        return Button {
            MXHaptics.shared.screeningChoice()
            store.themeModeRaw = id.rawValue
        } label: {
            VStack(spacing: MXSpace.xs) {
                VStack(spacing: 0) {
                    preview.inkDesk.frame(height: 16)
                    preview.inkLamp.frame(height: 12)
                    HStack(spacing: 0) {
                        preview.text1
                        preview.signal
                    }
                    .frame(height: 16)
                }
                .frame(width: 52, height: 44)
                .clipShape(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                        .strokeBorder(selected ? theme.signal : theme.rule, lineWidth: selected ? 2 : 1)
                )

                Text(id.displayName)
                    .mxFont(.meta)
                    .foregroundStyle(selected ? theme.text1 : theme.text2)
            }
            .frame(maxWidth: .infinity)
        }
        .buttonStyle(.plain)
    }

    private func iconChoice(_ title: String, name: String?) -> some View {
        Button(title) {
            UIApplication.shared.setAlternateIconName(name)
        }
        .mxFont(.meta)
        .foregroundStyle(theme.signal)
        .padding(.horizontal, MXSpace.s)
        .padding(.vertical, 6)
        .overlay(
            RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                .strokeBorder(theme.rule, lineWidth: 1)
        )
    }

    private func pickerRow(title: String, selection: Binding<String>, options: [(String, String)]) -> some View {
        HStack {
            Text(title)
                .mxFont(.body)
                .foregroundStyle(theme.text1)
            Spacer()
            Picker(title, selection: selection) {
                ForEach(options, id: \.0) { value, label in
                    Text(label).tag(value)
                }
            }
            .tint(theme.signal)
        }
        .frame(minHeight: MXHit.min)
    }

    private func keyValueRow(_ key: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(key)
                .mxFont(.body)
                .foregroundStyle(theme.text2)
            Spacer()
            Text(value)
                .mxFont(.meta)
                .foregroundStyle(theme.text1)
                .multilineTextAlignment(.trailing)
        }
        .frame(minHeight: 34)
    }
}

public struct AccountsSettingsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    public init() {}

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                MXSectionHeader("Connected accounts")
                ForEach(store.accounts) { account in
                    HStack(spacing: MXSpace.m) {
                        MXAccountMark(tag: account.shortTag, slot: store.accountSlot(for: account.id))
                        VStack(alignment: .leading, spacing: 2) {
                            Text(account.name)
                                .mxFont(.bodyStrong)
                                .foregroundStyle(theme.text1)
                            Text(account.email)
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                        }
                        Spacer()
                        if let provider = account.provider {
                            Text(provider)
                                .mxFont(.meta)
                                .foregroundStyle(theme.text3)
                        }
                    }
                    .padding(.horizontal, MXSpace.pageX)
                    .frame(minHeight: 56)
                }
            }
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationTitle("Accounts")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
    }
}
