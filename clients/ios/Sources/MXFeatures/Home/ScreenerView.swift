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

    @State private var senders: [MxrScreenerQueueEntry]?
    @State private var index = 0
    @State private var blockTarget: MxrScreenerQueueEntry?
    @State private var isBlocking = false
    @State private var letInCount = 0

    private let destinations: [Destination] = [
        Destination(id: "paper_trail", title: "Updates", glyph: .updates),
        Destination(id: "feed", title: "Reading", glyph: .reading)
    ]

    public init() {}

    private var queue: [MxrScreenerQueueEntry] { senders ?? [] }

    private var current: MxrScreenerQueueEntry? {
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

    private func displayName(_ item: MxrScreenerQueueEntry) -> String {
        if let name = item.display_name, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return name
        }
        return item.sender_email
    }

    private func senderCard(_ item: MxrScreenerQueueEntry) -> some View {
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
                        if item.display_name != nil {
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
                    Text(item.latest_subject.isEmpty ? "(no subject)" : item.latest_subject)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(theme.text1)
                        .fixedSize(horizontal: false, vertical: true)
                    Text(metaLine(item))
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                }
                Text("First-time sender waiting for your decision.")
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
                            decide(item, disposition: "allow")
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
                                decide(item, disposition: destination.id)
                            } label: {
                                MXFilterChipLabel(title: destination.title, isOn: false, glyph: destination.glyph)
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

    private func metaLine(_ item: MxrScreenerQueueEntry) -> String {
        let count = MailText.plural(Int(item.message_count), "message")
        return "\(count) · \(MXDate.compact(item.latest_at))"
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

    private func decide(_ item: MxrScreenerQueueEntry, disposition: String) {
        MXHaptics.shared.screeningChoice()
        if disposition == "allow" { letInCount += 1 }
        let store = self.store
        let name = displayName(item)
        Task {
            await store.screenSender(
                accountID: item.account_id,
                senderEmail: item.sender_email,
                disposition: disposition,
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

    private func blockProof(_ item: MxrScreenerQueueEntry) -> some View {
        let name = displayName(item)
        return MXProofSheet(
            title: "Screen out \(name)",
            explanation: "Future mail from \(item.sender_email) skips your Inbox and every box. This sender leaves the Screener.",
            items: [MXProofItem(id: item.id, primary: name, secondary: item.latest_subject)],
            applyTitle: "Screen out",
            isApplying: isBlocking,
            onApply: { Task { await block(item) } },
            onCancel: { blockTarget = nil }
        )
    }

    private func block(_ item: MxrScreenerQueueEntry) async {
        guard !isBlocking else { return }
        isBlocking = true
        await store.screenSender(
            accountID: item.account_id,
            senderEmail: item.sender_email,
            disposition: "deny",
            label: displayName(item)
        )
        isBlocking = false
        blockTarget = nil
        MXHaptics.shared.screeningChoice()
        advance()
    }
}
