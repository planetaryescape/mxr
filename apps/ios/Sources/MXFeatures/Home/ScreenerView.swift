import SwiftUI

public struct ScreenerView: View {
    private struct Destination: Identifiable {
        let id: String
        let title: String
        let glyph: MXGlyph
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    @Environment(\.dismiss) private var dismiss

    @State private var senders: [MxrNotSureItem]?
    @State private var index = 0
    @State private var snippets: [String: String] = [:]
    @State private var blockTarget: MxrNotSureItem?
    @State private var isBlocking = false
    @State private var letInCount = 0

    private let destinations: [Destination] = [
        Destination(id: "updates", title: "Updates", glyph: .updates),
        Destination(id: "reading", title: "Reading", glyph: .reading),
        Destination(id: "archive", title: "Archive", glyph: .archive)
    ]

    public init() {}

    private var queue: [MxrNotSureItem] { senders ?? [] }

    private var current: MxrNotSureItem? {
        queue.indices.contains(index) ? queue[index] : nil
    }

    public var body: some View {
        ScrollView {
            Group {
                if senders == nil {
                    ProgressView()
                        .tint(theme.text3)
                        .frame(maxWidth: .infinity, minHeight: 240)
                } else if let current {
                    senderCard(current)
                        .id(current.id)
                        .transition(advanceTransition)
                } else {
                    finished
                        .transition(.opacity)
                }
            }
            .padding(.bottom, MXSpace.xxl)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxLowTideWork(place: "screening", hasWork: current != nil)
        .mxInlineTitle(current == nil ? "Screener" : "\(index + 1) of \(queue.count)")
        .onAppear {
            if senders == nil { senders = store.newSenders }
        }
        .task(id: current?.id) { await loadSnippet() }
        .sheet(item: $blockTarget) { item in
            blockProof(item)
        }
    }

    private var advanceTransition: AnyTransition {
        if reduceMotion { return .opacity }
        return .asymmetric(
            insertion: .opacity.combined(with: .offset(x: MXMotion.autoAdvanceShift)),
            removal: .opacity.combined(with: .offset(x: -MXMotion.autoAdvanceShift))
        )
    }

    private func displayName(_ item: MxrNotSureItem) -> String {
        item.sender_name ?? item.sender_email
    }

    private func senderCard(_ item: MxrNotSureItem) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xl) {
            VStack(alignment: .leading, spacing: MXSpace.l) {
                HStack(spacing: MXSpace.m) {
                    MXAvatar(name: displayName(item), size: 56)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(displayName(item))
                            .mxFont(.title)
                            .foregroundStyle(theme.text1)
                            .lineLimit(2)
                            .accessibilityAddTraits(.isHeader)
                        if item.sender_name != nil {
                            Text(item.sender_email)
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                                .lineLimit(1)
                                .truncationMode(.middle)
                                .textSelection(.enabled)
                        }
                    }
                }
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    Text(item.subject)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(theme.text1)
                        .fixedSize(horizontal: false, vertical: true)
                    if let snippet = snippets[item.message_id], !snippet.isEmpty {
                        Text(snippet)
                            .mxFont(.body)
                            .foregroundStyle(theme.text2)
                            .lineLimit(5)
                    }
                }
                Text(reasonLine(item))
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(MXSpace.l)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                    .fill(theme.inkLamp)
            )

            if store.hasCapability("mail_triage") {
                VStack(alignment: .leading, spacing: MXSpace.m) {
                    Text("Do you want mail from \(displayName(item))?")
                        .mxFont(.bodyStrong)
                        .foregroundStyle(theme.text1)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: MXSpace.m) {
                        Button {
                            blockTarget = item
                        } label: {
                            Label("Screen out", systemImage: MXGlyph.block.systemName)
                        }
                        .buttonStyle(MXSecondaryButtonStyle(fullWidth: true, tone: .danger))
                        .accessibilityLabel("Screen out \(displayName(item))")
                        .accessibilityIdentifier("screener.out")

                        Button {
                            route(item, to: "messages")
                        } label: {
                            Label("Let in", systemImage: MXGlyph.check.systemName)
                        }
                        .buttonStyle(MXPrimaryButtonStyle(fullWidth: true))
                        .accessibilityLabel("Let \(displayName(item)) in")
                        .accessibilityIdentifier("screener.in")
                    }
                    Text("Or send future mail to")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .padding(.top, MXSpace.s)
                    HStack(spacing: MXSpace.s) {
                        ForEach(destinations) { destination in
                            Button {
                                route(item, to: destination.id)
                            } label: {
                                MXFilterChipLabel(title: destination.title, isOn: item.mode == destination.id, glyph: destination.glyph)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Send \(displayName(item)) to \(destination.title)")
                        }
                    }
                }
            } else {
                Text("Screening senders needs the Triage permission on this device.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.l)
    }

    private func reasonLine(_ item: MxrNotSureItem) -> String {
        let reason = ModeText.reason(item.line)
        return reason.isEmpty ? "First email from this address." : reason
    }

    private var finished: some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            MXEmptyState(
                title: queue.isEmpty ? "No one is waiting to get in." : "Everyone is screened.",
                next: queue.isEmpty ? "New senders wait here before they reach your Inbox." : finishedLine,
                lowTidePlace: "screening",
                lowTideSize: .small
            )
            MXSecondaryButton("Back to Inbox", fullWidth: true) { dismiss() }
                .padding(.horizontal, MXSpace.pageX)
        }
    }

    private var finishedLine: String {
        let others = queue.count - letInCount
        return "\(letInCount) let in. \(others) sent elsewhere or screened out."
    }

    private func route(_ item: MxrNotSureItem, to mode: String) {
        MXHaptics.shared.screeningChoice()
        if mode == "messages" { letInCount += 1 }
        let store = self.store
        let name = displayName(item)
        Task {
            await store.moveMessage(
                messageID: item.message_id,
                toMode: mode,
                senderRule: true,
                label: name
            )
        }
        advance()
    }

    private func advance() {
        withAnimation(reduceMotion ? .linear(duration: MXMotion.fast) : MXMotion.easeOut(duration: MXMotion.base)) {
            index += 1
        }
    }

    private func blockProof(_ item: MxrNotSureItem) -> some View {
        let name = displayName(item)
        return MXProofSheet(
            title: "Screen out \(name)",
            explanation: "Future mail from \(item.sender_email) skips your Inbox and every box. This email leaves the Screener.",
            items: [MXProofItem(id: item.message_id, primary: name, secondary: item.subject)],
            applyTitle: "Screen out",
            isApplying: isBlocking,
            onApply: { Task { await block(item) } },
            onCancel: { blockTarget = nil }
        )
    }

    private func block(_ item: MxrNotSureItem) async {
        guard !isBlocking else { return }
        isBlocking = true
        await store.blockSender(
            accountID: item.account_id,
            senderEmail: item.sender_email,
            label: displayName(item)
        )
        isBlocking = false
        blockTarget = nil
        MXHaptics.shared.screeningChoice()
        advance()
    }

    private func loadSnippet() async {
        guard let item = current, snippets[item.message_id] == nil else { return }
        guard let thread = await store.loadThread(threadID: item.thread_id) else { return }
        let message = thread.messages.first { $0.id == item.message_id } ?? thread.messages.first
        let body = thread.bodies.first { $0.message_id == item.message_id }?.text_plain
        let text = message?.snippet.isEmpty == false ? message?.snippet : body.map { ModeText.firstLines($0, count: 4) }
        snippets[item.message_id] = text ?? ""
    }
}
