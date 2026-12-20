import SwiftUI
import UIKit

public struct OnboardingConnectView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private enum ConnectMethod: Hashable {
        case accessKey
        case pair
        case localMac
    }

    private enum Field { case server, key, name }

    @FocusState private var focus: Field?
    @State private var method: ConnectMethod = .accessKey
    @State private var serverURL: String = ""
    @State private var accessKey: String = ""
    @State private var deviceName: String = UIDevice.current.name
    @State private var capSend: Bool = true
    @State private var capTriage: Bool = true
    @State private var capAI: Bool = true

    @State private var isWorking: Bool = false
    @State private var errorMessage: String?
    @State private var showFullChallenge: Bool = false
    @State private var activePairing: MxrPendingPairing?
    @State private var activeSecrets: PairingDraftSecrets?
    @State private var remainingSeconds: Int = 600
    @State private var pairingApproved: Bool = false
    @State private var pairingPollTask: Task<Void, Never>?

    public init() {}

    private var segments: [MXSegment<ConnectMethod>] {
        #if DEBUG
        [
            MXSegment(.accessKey, title: "Access key"),
            MXSegment(.pair, title: "Pair phone"),
            MXSegment(.localMac, title: "This Mac")
        ]
        #else
        [
            MXSegment(.accessKey, title: "Use an access key"),
            MXSegment(.pair, title: "Pair this phone")
        ]
        #endif
    }

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.l) {
                    VStack(spacing: MXSpace.m) {
                        HStack(spacing: MXSpace.m) {
                            MXMailMark()
                            Text("mxr")
                                .mxFont(.largeTitle, weight: 800, mono: true)
                                .foregroundStyle(theme.text1)
                                .accessibilityAddTraits(.isHeader)
                        }
                        Text("Your mail, from your own server.")
                            .mxFont(.body)
                            .multilineTextAlignment(.center)
                            .foregroundStyle(theme.text2)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.top, MXSpace.xxl)
                    .padding(.bottom, MXSpace.l)

                    if let pairing = activePairing {
                        pairingWaitingView(pairing)
                    } else {
                        MXSegmentedControl(selection: $method, segments: segments)
                            .disabled(isWorking)
                            .onChange(of: method) { _, _ in
                                errorMessage = nil
                                focus = nil
                            }

                        switch method {
                        case .accessKey:
                            accessKeyForm
                        case .pair:
                            pairForm
                        case .localMac:
                            localMacForm
                        }

                        if let errorMessage {
                            Text(errorMessage)
                                .mxFont(.meta)
                                .foregroundStyle(theme.danger)
                        }

                        Button {
                            focus = nil
                            store.enterSampleMode()
                        } label: {
                            HStack(spacing: MXSpace.m) {
                                HomeGlyphTile(glyph: .read)
                                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                                    Text("Try with sample mail")
                                        .mxFont(.bodyStrong)
                                        .foregroundStyle(theme.text1)
                                    Text("Explore the inbox without a server.")
                                        .mxFont(.meta)
                                        .foregroundStyle(theme.text2)
                                }
                                Spacer(minLength: 0)
                                MXIcon(.chevronRight, size: .meta)
                                    .foregroundStyle(theme.text2)
                                    .accessibilityHidden(true)
                            }
                            .multilineTextAlignment(.leading)
                            .padding(MXSpace.l)
                            .background(theme.inkLamp)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.mxRow)
                        .clipShape(RoundedRectangle(cornerRadius: MXRadius.card))
                        .disabled(isWorking)
                        .accessibilityLabel("Try with sample mail")
                        .accessibilityHint("Explore the inbox without a server")
                        .accessibilityIdentifier("connect.sample")
                        .padding(.top, MXSpace.l)
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.bottom, MXSpace.xxl)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(theme.inkDesk.ignoresSafeArea())
        }
        .onDisappear {
            pairingPollTask?.cancel()
        }
    }

    private var accessKeyForm: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            labeledField(
                label: "Server",
                placeholder: "https://mxr.example.com",
                text: $serverURL,
                keyboard: .URL
            )

            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text("Access key")
                    .mxFont(.control)
                    .foregroundStyle(theme.text1)
                HStack(spacing: MXSpace.xs) {
                    SecureField("Key from your server", text: $accessKey)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .focused($focus, equals: .key)
                        .submitLabel(.go)
                        .onSubmit { connectIfReady() }
                        .accessibilityLabel("Access key")
                    Button("Paste") {
                        if let text = UIPasteboard.general.string {
                            accessKey = text.trimmingCharacters(in: .whitespacesAndNewlines)
                            errorMessage = nil
                        } else {
                            errorMessage = "Copy an access key, then tap Paste."
                        }
                    }
                    .buttonStyle(.mxQuiet)
                }
                .padding(.leading, MXSpace.m)
                .padding(.trailing, MXSpace.xs)
                .modifier(ConnectionFieldStyle(focused: focus == .key))

                Text("Run `mxr serve key create` on your server to get a key.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .padding(.top, MXSpace.xs)

                if !accessKey.isEmpty, let hint = MxrAPIClient.validateAccessKeyShape(accessKey) {
                    Text(hint)
                        .mxFont(.meta)
                        .foregroundStyle(theme.cue)
                }
            }

            MXPrimaryButton(isWorking ? "Connecting…" : "Connect", fullWidth: true, action: connectIfReady)
                .disabled(!canConnect)
        }
    }

    private var canConnect: Bool {
        !isWorking && !serverURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && MxrAPIClient.validateAccessKeyShape(accessKey) == nil
    }

    private func connectIfReady() {
        guard canConnect else { return }
        focus = nil
        Task { await submitAccessKey() }
    }

    private var pairForm: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            labeledField(
                label: "Server",
                placeholder: "https://mxr.example.com",
                text: $serverURL,
                keyboard: .URL
            )

            labeledField(
                label: "Name for this phone",
                placeholder: "My iPhone",
                text: $deviceName,
                keyboard: .default,
                field: .name
            )

            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text("THIS PHONE MAY")
                    .mxFont(.eyebrow)
                    .foregroundStyle(theme.text3)
                    .padding(.bottom, 2)

                capabilityRow(title: "Read mail", note: "Required", binding: .constant(true), disabled: true)
                capabilityRow(title: "Send mail", note: nil, binding: $capSend, disabled: false)
                capabilityRow(title: "Sort, file and tick off", note: nil, binding: $capTriage, disabled: false)
                capabilityRow(title: "Drafts and summaries", note: nil, binding: $capAI, disabled: false)
            }

            MXPrimaryButton(isWorking ? "Requesting..." : "Request access", fullWidth: true) {
                Task { await submitPairing() }
            }
            .disabled(isWorking || serverURL.trimmingCharacters(in: .whitespaces).isEmpty)
        }
    }

    private var localMacForm: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            labeledField(
                label: "Local bridge URL",
                placeholder: "http://127.0.0.1:42829",
                text: $serverURL,
                keyboard: .URL
            )
            Text("Connects to a local mxr web bridge on your Mac for simulator testing.")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)

            MXPrimaryButton(isWorking ? "Connecting..." : "Connect to local bridge", fullWidth: true) {
                Task { await submitLocalMac() }
            }
            .disabled(isWorking)
        }
        .onAppear {
            if serverURL.isEmpty {
                serverURL = "http://127.0.0.1:42829"
            }
        }
    }

    private func pairingWaitingView(_ pairing: MxrPendingPairing) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text("Approve this phone on your computer")
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)
                Text("Run mxr serve pair approve \(pairing.request_id) or open Settings > Remote access in mxr, and check that the code matches.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
            }

            VStack(alignment: .leading, spacing: MXSpace.s) {
                Text(formatChallenge(pairing.challenge, full: showFullChallenge))
                    .mxFont(.display, mono: true)
                    .foregroundStyle(pairingApproved ? theme.ok : theme.text1)
                    .textSelection(.enabled)

                Button(showFullChallenge ? "Hide full code" : "Show full code") {
                    showFullChallenge.toggle()
                }
                .mxFont(.control)
                .foregroundStyle(theme.signal)
            }
            .padding(MXSpace.l)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(theme.inkLamp)

            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text(pairing.capabilities.joined(separator: " · "))
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)

                let mins = remainingSeconds / 60
                let secs = remainingSeconds % 60
                Text(String(format: "Expires in %d:%02d", mins, secs))
                    .mxFont(.meta)
                    .foregroundStyle(remainingSeconds < 60 ? theme.cue : theme.text3)

                HStack(spacing: MXSpace.s) {
                    MXLiveDot(tone: pairingApproved ? .ok : .signal, pulses: !pairingApproved)
                    Text(pairingApproved ? "Approved" : "Waiting for approval")
                        .mxFont(.meta)
                        .foregroundStyle(pairingApproved ? theme.ok : theme.text2)
                }
            }

            MXDestructiveButton("Cancel") {
                cancelPairing(pairing)
            }
        }
    }

    private func labeledField(
        label: String,
        placeholder: String,
        text: Binding<String>,
        keyboard: UIKeyboardType,
        field: Field = .server
    ) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            Text(label)
                .mxFont(.control)
                .foregroundStyle(theme.text1)
            TextField(placeholder, text: text)
                .keyboardType(keyboard)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .mxFont(.body)
                .foregroundStyle(theme.text1)
                .focused($focus, equals: field)
                .submitLabel(field == .server && method != .localMac ? .next : .done)
                .onSubmit {
                    if field == .server && method != .localMac {
                        focus = method == .accessKey ? .key : .name
                    } else {
                        focus = nil
                    }
                }
                .accessibilityLabel(label)
                .padding(.horizontal, MXSpace.m)
                .modifier(ConnectionFieldStyle(focused: focus == field))
        }
    }

    private func capabilityRow(title: String, note: String?, binding: Binding<Bool>, disabled: Bool) -> some View {
        Toggle(isOn: binding) {
            HStack(spacing: MXSpace.s) {
                Text(title)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                if let note {
                    Text(note)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                }
            }
        }
        .tint(theme.signal)
        .disabled(disabled)
        .frame(minHeight: MXHit.min)
    }

    private func formatChallenge(_ raw: String, full: Bool) -> String {
        let slice = full ? raw : String(raw.prefix(12))
        var groups: [String] = []
        var idx = slice.startIndex
        while idx < slice.endIndex {
            let next = slice.index(idx, offsetBy: 4, limitedBy: slice.endIndex) ?? slice.endIndex
            groups.append(String(slice[idx..<next]))
            idx = next
        }
        return groups.joined(separator: "  ")
    }

    private func submitAccessKey() async {
        errorMessage = nil
        isWorking = true
        defer { isWorking = false }
        do {
            try await store.connectWithAccessKey(
                serverURL: serverURL,
                accessToken: accessKey,
                deviceName: deviceName
            )
            MXHaptics.shared.pairingApproved()
        } catch {
            errorMessage = error.localizedDescription
            MXHaptics.shared.failure()
        }
    }

    private func submitLocalMac() async {
        errorMessage = nil
        isWorking = true
        defer { isWorking = false }
        let target = serverURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "http://127.0.0.1:42829"
            : serverURL
        do {
            let token = try await store.api.fetchLocalDebugToken(serverURL: target)
            try await store.connectWithAccessKey(
                serverURL: target,
                accessToken: token,
                deviceName: deviceName
            )
            MXHaptics.shared.pairingApproved()
        } catch {
            errorMessage = error.localizedDescription
            MXHaptics.shared.failure()
        }
    }

    private func submitPairing() async {
        errorMessage = nil
        isWorking = true
        defer { isWorking = false }
        var caps = ["mail_read"]
        if capSend { caps.append("mail_send") }
        if capTriage { caps.append("mail_triage") }
        if capAI { caps.append("mail_ai") }
        let secrets = PairingDraftSecrets.generate()
        do {
            let pairing = try await store.api.startPairing(
                serverURL: serverURL,
                deviceName: deviceName,
                capabilities: caps,
                secrets: secrets
            )
            activeSecrets = secrets
            activePairing = pairing
            if let exp = pairing.expires_at {
                remainingSeconds = max(1, Int(exp.timeIntervalSinceNow))
            } else {
                remainingSeconds = 600
            }
            startPairingPoll(pairing: pairing, secrets: secrets)
        } catch {
            errorMessage = error.localizedDescription
            MXHaptics.shared.failure()
        }
    }

    private func startPairingPoll(pairing: MxrPendingPairing, secrets: PairingDraftSecrets) {
        pairingPollTask?.cancel()
        pairingPollTask = Task {
            var pollDelay = 3
            while !Task.isCancelled && remainingSeconds > 0 {
                try? await Task.sleep(for: .seconds(1))
                remainingSeconds = max(0, remainingSeconds - 1)
                if remainingSeconds % pollDelay != 0 { continue }
                do {
                    let client = try await store.api.claimPairing(
                        serverURL: serverURL,
                        requestID: pairing.request_id,
                        secrets: secrets
                    )
                    pairingApproved = true
                    MXHaptics.shared.pairingApproved()
                    try? await Task.sleep(for: .milliseconds(600))
                    try await store.completePairing(
                        serverURL: serverURL,
                        client: client,
                        secrets: secrets,
                        deviceName: deviceName
                    )
                    return
                } catch MxrAPIError.pairingPending {
                    pollDelay = min(10, pollDelay + 1)
                } catch MxrAPIError.pairingRejected {
                    activePairing = nil
                    errorMessage = "The computer turned this request down."
                    MXHaptics.shared.failure()
                    return
                } catch MxrAPIError.pairingExpired {
                    activePairing = nil
                    errorMessage = "This request expired after 10 minutes."
                    MXHaptics.shared.failure()
                    return
                } catch {
                    pollDelay = min(10, pollDelay + 2)
                }
            }
            if !Task.isCancelled && remainingSeconds == 0 {
                activePairing = nil
                errorMessage = "This request expired after 10 minutes."
            }
        }
    }

    private func cancelPairing(_ pairing: MxrPendingPairing) {
        pairingPollTask?.cancel()
        let cleanup = activeSecrets?.cleanupSecret ?? ""
        activePairing = nil
        activeSecrets = nil
        Task {
            await store.api.abandonPairing(serverURL: serverURL, requestID: pairing.request_id, cleanupSecret: cleanup)
        }
    }
}

private struct ConnectionFieldStyle: ViewModifier {
    @Environment(\.mxTheme) private var theme
    let focused: Bool

    func body(content: Content) -> some View {
        content
            .frame(minHeight: MXHit.min + MXSpace.s)
            .background(theme.inkFill, in: RoundedRectangle(cornerRadius: MXRadius.control))
            .overlay {
                RoundedRectangle(cornerRadius: MXRadius.control)
                    .strokeBorder(focused ? theme.signal : theme.ruleStrong, lineWidth: focused ? MXSize.landingLine : 1)
                    .allowsHitTesting(false)
            }
    }
}
