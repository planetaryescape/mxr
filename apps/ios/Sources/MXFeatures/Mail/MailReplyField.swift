import SwiftUI

struct ReplyRecipientReview: ViewModifier {
    let model: ComposeModel?

    func body(content: Content) -> some View {
        content.alert(
            "Which recipients should get this reply?",
            isPresented: Binding(
                get: { model?.showsRecipientReview == true },
                set: { model?.showsRecipientReview = $0 }
            ),
            presenting: model?.suggestedRecipients
        ) { suggested in
            if !suggested.to.isEmpty || !suggested.cc.isEmpty {
                Button("Use server list") { model?.chooseReplyRecipients(useServer: true) }
            }
            Button("Keep my list") { model?.chooseReplyRecipients(useServer: false) }
            Button("Cancel", role: .cancel) {}
        } message: { suggested in
            if let model {
                let current = DraftReplyRecipients(to: model.to, cc: model.cc)
                let next = model.failedAttachments.isEmpty ? "Tap Send again after you choose." : "Retry the upload after you choose."
                Text("Your draft\n\(current.summary)\n\nServer reply list\n\(suggested.summary)\n\n\(next)")
            }
        }
    }
}

struct MailReplyScroll: ViewModifier {
    let focused: Bool
    let draft: MailReplyDraft
    @State private var position = ScrollPosition()

    func body(content: Content) -> some View {
        content
            .scrollDismissesKeyboard(.interactively)
            .scrollPosition($position)
            .onScrollGeometryChange(for: CGFloat.self) { geometry in
                let insets = geometry.contentInsets
                return max(0, geometry.contentSize.height + insets.top + insets.bottom - geometry.containerSize.height)
            } action: { previous, bottom in
                if focused, bottom > previous { position.scrollTo(y: bottom) }
            }
            .onChange(of: focused) { _, editing in
                if editing { position.scrollTo(edge: .bottom) }
            }
            .onChange(of: draft.restoreRevision) {
                if !focused { position.scrollTo(edge: .bottom) }
            }
    }
}

struct MailReplyField: View {
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(AppStore.self) private var store

    let draft: MailReplyDraft
    let trigger: ComposeTrigger
    let focus: FocusState<Bool>.Binding
    let placeholder: String
    let isSending: Bool
    let expand: () -> Void
    let send: () -> Void

    private var hasError: Bool { draft.error != nil || draft.model?.saveError != nil }

    private var editing: Bool {
        focus.wrappedValue || !draft.text.isEmpty || draft.model?.attachments.isEmpty == false || typeSize.isAccessibilitySize || hasError
    }

    private var input: Binding<String> {
        Binding(
            get: { draft.text },
            set: { draft.update($0, for: trigger, store: store) }
        )
    }

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            if let model = draft.model, !draft.isStarting, editing {
                Text(model.replyRecipientSummary)
                    .mxFont(.meta, weight: 600)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, MXSpace.m)
                    .padding(.top, MXSpace.s)
            }
            HStack(spacing: MXSpace.xs) {
                TextField(placeholder, text: input, axis: .vertical)
                    .mxFont(.reading)
                    .foregroundStyle(theme.text1)
                    .lineLimit(1...8)
                    .focused(focus)
                    .disabled(isSending || draft.isRestoring)
                    .padding(.horizontal, MXSpace.m)
                    .padding(.vertical, MXSpace.s)
                    .frame(minHeight: MXHit.min)
                    .accessibilityIdentifier("mail.replyField")
                if !editing { expandButton }
            }
            if let attachments = draft.model?.attachments, !attachments.isEmpty {
                Button(action: expand) {
                    HStack(spacing: MXSpace.s) {
                        MXIcon(.attachment, size: .meta)
                        Text(attachments.count == 1 ? attachments[0].name : MailText.plural(attachments.count, "attachment"))
                            .mxFont(.meta, weight: 600)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    .padding(.horizontal, MXSpace.m)
                    .frame(minHeight: MXHit.min)
                    .foregroundStyle(theme.signal)
                }
                .disabled(draft.isStarting || isSending)
                .accessibilityHint("Review attachments in the full composer")
            }
            if let status = draft.status {
                Text(status)
                    .mxFont(.meta)
                    .foregroundStyle(hasError ? theme.danger : theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, MXSpace.m)
                    .padding(.bottom, MXSpace.xs)
            }
            if editing {
                HStack(spacing: MXSpace.s) {
                    expandButton
                    Spacer(minLength: 0)
                    Button(action: send) {
                        HStack(spacing: MXSpace.xs) {
                            if isSending {
                                ProgressView().tint(theme.onSignal)
                            } else {
                                MXIcon(.send, size: .meta)
                            }
                            Text("Send")
                        }
                    }
                    .buttonStyle(.mxPrimary)
                    .disabled(draft.isStarting || draft.model == nil || isSending || draft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityLabel("Send reply")
                    .accessibilityIdentifier("mail.replySend")
                }
                .padding(.horizontal, MXSpace.xs)
                .padding(.bottom, MXSpace.xs)
                .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: MXMotion.riseDistance)))
            }
        }
        .padding(MXSpace.xs)
        .background(theme.inkLamp, in: RoundedRectangle(cornerRadius: MXRadius.card))
        .overlay {
            RoundedRectangle(cornerRadius: MXRadius.card)
                .strokeBorder(focus.wrappedValue ? theme.signal : theme.rule, lineWidth: focus.wrappedValue ? MXSize.landingLine : 1)
                .allowsHitTesting(false)
        }
        .task(id: store.savedReplyRevision) { await draft.restore(trigger, store: store) }
        .modifier(ReplyRecipientReview(model: draft.model))
        .animation(reduceMotion ? MXMotion.fade : MXMotion.easeOut(duration: MXMotion.base), value: editing)
    }

    private var expandButton: some View {
        Button(action: expand) {
            MXIcon(.expand, size: .row)
                .foregroundStyle(theme.text2)
                .frame(width: MXHit.min, height: MXHit.min)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(draft.isStarting || isSending)
        .accessibilityLabel("Open in the full composer")
        .accessibilityHint("Add recipients and attachments")
    }
}
