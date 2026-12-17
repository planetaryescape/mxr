import SwiftUI

struct DevicesSettingsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let commands: [(String, String)] = [
        ("List devices and phones", "mxr serve clients"),
        ("Remove one", "mxr serve clients revoke <id> --confirm"),
        ("List access keys", "mxr serve key list"),
        ("Create an access key", "mxr serve key create <name>"),
        ("Revoke an access key", "mxr serve key revoke <id> --confirm")
    ]

    var body: some View {
        SettingsScaffold("Devices and access keys") {
            HomeSectionTitle("This phone")
            HomeCard {
                SettingsRow(title: "Name", showsDivider: true) {
                    trailing(store.credentials?.deviceName ?? UIDevice.current.name)
                }
                SettingsRow(title: "Server", showsDivider: true) {
                    trailing(store.credentials?.serverURL ?? "Not connected")
                }
                SettingsRow(title: "Can do", showsDivider: false) {
                    trailing(capabilities)
                }
            }
            SettingsNote("To remove this phone, use Sign out of this server at the bottom of Settings.")

            HomeSectionTitle("Other devices, passkeys and keys")
            SettingsNote("For safety, your server only lets a signed-in browser or your computer see and remove devices, passkeys and access keys. This phone cannot list them.")
            WebFallbackCard(
                title: "Manage devices in the web app",
                explanation: "The web app lists signed-in browsers, phones and passkeys, and approves new devices.",
                webPath: "/settings/devices"
            )
            .padding(.top, MXSpace.s)

            HomeSectionTitle("On your computer")
            HomeCard {
                ForEach(Array(commands.enumerated()), id: \.offset) { index, item in
                    commandRow(item.0, command: item.1, showsDivider: index < commands.count - 1)
                }
            }
            SettingsNote("An access key's secret is shown once, when you create it.")
        }
    }

    private var capabilities: String {
        let names = (store.credentials?.capabilities ?? []).map { capability -> String in
            switch capability {
            case "mail_read": "Read"
            case "mail_send": "Send"
            case "mail_triage": "Triage"
            case "mail_ai": "Drafts and summaries"
            default: capability
            }
        }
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
}
