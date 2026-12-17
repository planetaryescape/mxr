import SwiftUI

public struct NewSenderScreeningSheet: View {
    private struct Choice: Identifiable {
        let id: String
        let title: String
        let glyph: MXGlyph
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    @Environment(\.dismiss) private var dismiss

    private let senders: [MxrNotSureItem]

    @State private var index = 0
    @State private var snippets: [String: String] = [:]
    @State private var blockTarget: MxrNotSureItem?
    @State private var isBlocking = false

    private let choices: [Choice] = [
        Choice(id: "messages", title: "Messages", glyph: .messages),
        Choice(id: "updates", title: "Updates", glyph: .updates),
        Choice(id: "reading", title: "Reading", glyph: .reading),
        Choice(id: "archive", title: "Archive", glyph: .archive)
    ]

    public init(senders: [MxrNotSureItem]) {
        var seen = Set<String>()
        self.senders = senders.filter { seen.insert($0.sender_email.lowercased()).inserted }
    }

    private var current: MxrNotSureItem? {
        senders.indices.contains(index) ? senders[index] : nil
    }

    public var body: some View {
        NavigationStack {
            ScrollView {
                Group {
                    if let current {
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
            .background(theme.inkOverlay.ignoresSafeArea())
            .mxLowTideWork(place: "screening", hasWork: current != nil)
            .navigationTitle(current == nil ? "New senders" : "New sender · \(index + 1) of \(senders.count)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(theme.signal)
                }
            }
            .task(id: current?.id) { await loadSnippet() }
            .sheet(item: $blockTarget) { item in
                blockProof(item)
            }
        }
        .presentationDetents([.large])
        .presentationBackground(theme.inkOverlay)
        .presentationDragIndicator(.visible)
    }

    private var advanceTransition: AnyTransition {
        if reduceMotion { return .opacity }
        return .asymmetric(
            insertion: .opacity.combined(with: .offset(x: MXMotion.autoAdvanceShift)),
            removal: .opacity.combined(with: .offset(x: -MXMotion.autoAdvanceShift))
        )
    }

    private func senderCard(_ item: MxrNotSureItem) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text(item.sender_name ?? item.sender_email)
                    .mxFont(.display)
                    .foregroundStyle(theme.text1)
                    .accessibilityAddTraits(.isHeader)
                if item.sender_name != nil {
                    Text(item.sender_email)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .textSelection(.enabled)
                }
            }
            Text(item.subject)
                .mxFont(.heading)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
            if let snippet = snippets[item.message_id], !snippet.isEmpty {
                Text(snippet)
                    .mxFont(.reading)
                    .foregroundStyle(theme.text2)
                    .lineLimit(4)
            }
            MXWhyHereLine(
                modeGlyph: .arrivals,
                reason: ModeText.reason(item.line).isEmpty ? "this is the first email from this address" : ModeText.reason(item.line),
                status: "Not sure"
            )
            MXHairline()
            if store.hasCapability("mail_triage") {
                LazyVGrid(
                    columns: [GridItem(.flexible(), spacing: MXHit.gap), GridItem(.flexible(), spacing: MXHit.gap)],
                    spacing: MXHit.gap
                ) {
                    ForEach(choices) { choice in
                        choiceButton(choice, item: item)
                    }
                }
                MXDestructiveButton("Block sender", glyph: .block, fullWidth: true) {
                    blockTarget = item
                }
                .accessibilityLabel("Block \(item.sender_name ?? item.sender_email)")
            } else {
                Text("Sorting senders needs the Triage permission on this device.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.xl)
    }

    private func choiceButton(_ choice: Choice, item: MxrNotSureItem) -> some View {
        Button {
            choose(choice, for: item)
        } label: {
            HStack(spacing: MXSpace.s) {
                MXIcon(choice.glyph, size: .row)
                    .accessibilityHidden(true)
                Text(choice.title)
                    .mxFont(.control)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .foregroundStyle(item.mode == choice.id ? theme.text1 : theme.text2)
            .padding(.horizontal, MXSpace.m)
            .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                    .fill(theme.inkFill)
            )
            .overlay(
                RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                    .strokeBorder(item.mode == choice.id ? theme.signal : theme.rule, lineWidth: 1)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Send \(item.sender_name ?? item.sender_email) to \(choice.title)")
    }

    private var finished: some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            MXEmptyState(
                title: "All new senders sorted.",
                next: senders.isEmpty ? nil : "You taught mxr where \(senders.count) \(senders.count == 1 ? "sender goes" : "senders go").",
                lowTidePlace: "screening",
                lowTideSize: .small
            )
            MXSecondaryButton("Done", fullWidth: true) { dismiss() }
                .padding(.horizontal, MXSpace.pageX)
        }
    }

    private func choose(_ choice: Choice, for item: MxrNotSureItem) {
        MXHaptics.shared.screeningChoice()
        let store = self.store
        let name = item.sender_name ?? item.sender_email
        Task {
            await store.moveMessage(
                messageID: item.message_id,
                toMode: choice.id,
                senderRule: true,
                label: name
            )
        }
        withAnimation(reduceMotion ? .linear(duration: MXMotion.fast) : MXMotion.easeOut(duration: MXMotion.base)) {
            index += 1
        }
    }

    private func blockProof(_ item: MxrNotSureItem) -> some View {
        let name = item.sender_name ?? item.sender_email
        return MXProofSheet(
            title: "Block \(name)",
            explanation: "Future mail from \(item.sender_email) skips every mode. This email leaves New senders.",
            items: [MXProofItem(id: item.message_id, primary: name, secondary: item.subject)],
            applyTitle: "Block",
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
            label: item.sender_name ?? item.sender_email
        )
        isBlocking = false
        blockTarget = nil
        MXHaptics.shared.screeningChoice()
        withAnimation(reduceMotion ? .linear(duration: MXMotion.fast) : MXMotion.easeOut(duration: MXMotion.base)) {
            index += 1
        }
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
