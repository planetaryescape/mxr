import SwiftUI

struct PersonAckProof: Sendable {
    let threadID: String
    let text: String
    let toName: String
    let from: String?
    let previewToken: String?
}

@MainActor
enum ModeUndoSend {
    static func hold(
        store: AppStore,
        seconds: Int,
        label: String,
        onCancel: (@MainActor @Sendable () -> Void)? = nil,
        commit: @escaping @MainActor @Sendable () async -> Void
    ) {
        guard seconds > 0 else {
            Task { await commit() }
            return
        }
        let gate = ModeSendGate()
        store.showToast(UndoToastState(
            message: label,
            glyphName: MXGlyph.send.systemName,
            canUndo: true,
            duration: TimeInterval(seconds),
            isUndoSendCountdown: true
        ) {
            gate.isCancelled = true
            onCancel?()
            store.showToast(UndoToastState(message: "Not sent.", glyphName: MXGlyph.undo.systemName, canUndo: false))
        })
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(seconds))
            guard !gate.isCancelled else { return }
            await commit()
        }
    }
}

public struct PersonPageView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.mxReducesMotion) private var reduceMotion

    private let personKey: String
    private let accountID: String?
    private let onNavigate: (AppRoute) -> Void

    @State private var topicID: String?
    @State private var page: MxrPersonPageData?
    @State private var loadError: String?
    @State private var doneTopicIDs: Set<String> = []
    @State private var expandedEarlier: Set<String> = []
    @State private var reply = MailReplyDraft()
    @State private var isSending = false
    @State private var ackProof: PersonAckProof?
    @State private var isPreparingAck = false
    @State private var moveTarget: ModeMoveTarget?
    @State private var showsMakeTodo = false
    @FocusState private var replyFocused: Bool

    public init(personKey: String, accountID: String?, initialTopicID: String?, onNavigate: @escaping (AppRoute) -> Void) {
        self.personKey = personKey
        self.accountID = accountID
        self.onNavigate = onNavigate
        self._topicID = State(initialValue: initialTopicID)
    }

    private var actions: ModeActions { ModeActions(store: store) }

    private var conversation: MxrConversationData? { page?.conversation }

    private var currentThreadID: String? {
        conversation?.thread_id ?? topicID
    }

    private var openTopics: [MxrMessagesTopic] {
        (page?.topics ?? []).filter { !doneTopicIDs.contains($0.thread_id) }
    }

    private var personName: String {
        page?.row.title ?? personKey.replacingOccurrences(of: "person:", with: "")
    }

    private var firstName: String {
        personName.split(separator: " ").first.map(String.init) ?? personName
    }

    public var body: some View {
        ScrollView {
            Group {
                if let page {
                    content(page)
                        .id(currentThreadID)
                        .transition(advanceTransition)
                } else if let loadError {
                    MXErrorState(
                        title: "Could not open this conversation.",
                        stillWorks: "Messages and your other modes still work.",
                        fixTitle: "Try again",
                        onFix: { Task { await load() } },
                        details: loadError
                    )
                } else {
                    MXSkeletonList(isLoading: true, rowCount: 5, hasLead: false) { EmptyView() }
                }
            }
            .padding(.bottom, MXSpace.xl)
        }
        .modifier(MailReplyScroll(focused: replyFocused, draft: reply))
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { bottomBar }
        .toolbarVisibility(replyFocused ? .hidden : .automatic, for: .bottomBar)
        .task(id: topicID) { await load() }
        .onDisappear {
            if !isSending {
                Task { [reply] in await reply.save() }
            }
        }
        .onChange(of: store.mailRevision) { _, _ in
            Task { await load() }
        }
        .sheet(item: $moveTarget) { target in
            MoveToModeSheet(
                messageID: target.messageID,
                senderLabel: target.senderLabel,
                subjectLabel: target.subjectLabel,
                initialSenderRule: target.senderRule
            ) { _ in
                if let threadID = currentThreadID {
                    advance(after: threadID)
                }
            }
        }
        .sheet(isPresented: $showsMakeTodo) {
            if let latest = conversation?.messages.last {
                MakeTodoSheet(messageID: latest.message_id, suggestedTitle: conversation?.subject ?? "Reply to \(firstName)")
            }
        }
    }

    private var advanceTransition: AnyTransition {
        if reduceMotion { return .opacity }
        return .asymmetric(
            insertion: .opacity.combined(with: .offset(x: MXMotion.autoAdvanceShift)),
            removal: .opacity.combined(with: .offset(x: -MXMotion.autoAdvanceShift))
        )
    }

    @ViewBuilder
    private func content(_ page: MxrPersonPageData) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: MXSpace.s) {
                HStack(alignment: .center, spacing: MXSpace.m) {
                    MXAvatar(name: page.row.title, size: MXSize.mailMark)
                    VStack(alignment: .leading, spacing: MXSpace.xs) {
                        Text(page.row.title)
                            .mxFont(.display)
                            .foregroundStyle(theme.text1)
                            .accessibilityAddTraits(.isHeader)
                        if !page.relationship_line.isEmpty {
                            Text(page.relationship_line)
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                topicMenu
                    .padding(.top, MXSpace.s)
                if let with = openTopics.first(where: { $0.thread_id == currentThreadID })?.with, !with.isEmpty {
                    Text("People: \(with.joined(separator: ", "))")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .lineLimit(2)
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.readerTop)
            .padding(.bottom, MXSpace.l)

            if let conversation {
                conversationBody(conversation)
            } else {
                Text("No messages in this topic yet.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
                    .padding(.horizontal, MXSpace.pageX)
            }
        }
    }

    @ViewBuilder
    private var topicMenu: some View {
        let topics = openTopics
        if let current = topics.firstIndex(where: { $0.thread_id == currentThreadID }) ?? (topics.isEmpty ? nil : 0) {
            let topic = topics[current]
            if topics.count == 1 {
                Text(topic.subject)
                    .mxFont(.heading)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
            } else {
                Menu {
                    ForEach(topics) { option in
                        Button {
                            topicID = option.thread_id
                        } label: {
                            if option.thread_id == topic.thread_id {
                                Label(option.subject, systemImage: MXGlyph.check.systemName)
                            } else {
                                Text(option.subject)
                            }
                        }
                    }
                } label: {
                    HStack(spacing: MXSpace.xs) {
                        Text("\(topic.subject) · \(current + 1) of \(topics.count)")
                            .mxFont(.heading)
                            .foregroundStyle(theme.text1)
                            .lineLimit(3)
                            .multilineTextAlignment(.leading)
                        MXIcon(.chevronDown, size: .meta)
                            .foregroundStyle(theme.text3)
                    }
                    .frame(minHeight: MXHit.min)
                    .contentShape(Rectangle())
                }
                .disabled(isSending)
                .accessibilityLabel("Topic: \(topic.subject), \(current + 1) of \(topics.count)")
            }
        }
    }

    @ViewBuilder
    private func conversationBody(_ conversation: MxrConversationData) -> some View {
        let messages = conversation.messages
        let earlier = Array(messages.dropLast())
        MXHairline()
        if conversation.earlier_count > 0 {
            Button {
                onNavigate(.thread(threadID: conversation.thread_id))
            } label: {
                HStack {
                    Text("\(conversation.earlier_count) earlier in the full thread")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                    Spacer()
                    MXIcon(.chevronRight, size: .meta)
                        .foregroundStyle(theme.text3)
                }
                .padding(.horizontal, MXSpace.pageX)
                .frame(minHeight: MXHit.min)
                .contentShape(Rectangle())
            }
            .buttonStyle(.mxRow)
            MXHairline()
        }
        ForEach(earlier) { message in
            earlierMessage(message)
            if expandedEarlier.contains(message.message_id), !message.attachments.isEmpty {
                MailAttachmentList(message: message)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.bottom, MXSpace.s)
            }
            MXHairline()
        }
        if let latest = messages.last {
            latestMessage(latest)
            VStack(alignment: .leading, spacing: MXSpace.l) {
                MXWhyHereLine(
                    modeGlyph: .messages,
                    reason: whyReason,
                    onMoveEmail: actions.canTriage ? {
                        moveTarget = ModeMoveTarget(
                            messageID: latest.message_id,
                            senderLabel: senderName(latest),
                            subjectLabel: conversation.subject,
                            senderRule: false
                        )
                    } : nil,
                    onMoveSender: actions.canTriage ? {
                        moveTarget = ModeMoveTarget(
                            messageID: latest.message_id,
                            senderLabel: senderName(latest),
                            subjectLabel: conversation.subject,
                            senderRule: true
                        )
                    } : nil
                )
                .disabled(isSending)
                if actions.canSend {
                    replyComposer(conversation)
                    if !replyFocused && reply.text.isEmpty && !reply.isStarting {
                        ackArea(conversation)
                    }
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.l)
        }
    }

    private var whyReason: String {
        guard let page else { return "" }
        let source = page.header_line.isEmpty ? page.row.why : page.header_line
        let reason = ModeText.reason(source)
        return reason.isEmpty ? "it is your turn with \(firstName)" : reason
    }

    private func senderName(_ message: MxrConversationMessage) -> String {
        message.from_me ? "You" : message.from.displayName
    }

    private func earlierMessage(_ message: MxrConversationMessage) -> some View {
        let expanded = expandedEarlier.contains(message.message_id)
        return Button {
            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                if expanded {
                    expandedEarlier.remove(message.message_id)
                } else {
                    expandedEarlier.insert(message.message_id)
                }
            }
        } label: {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                    Text("\(senderName(message)) · \(MXDate.received(message.date))")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .lineLimit(1)
                    Spacer(minLength: MXSpace.s)
                    MXIcon(expanded ? .chevronDown : .chevronRight, size: .meta)
                        .foregroundStyle(theme.text3)
                        .accessibilityHidden(true)
                }
                if expanded {
                    Text(message.text)
                        .mxFont(.reading)
                        .foregroundStyle(theme.text1)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                } else {
                    Text(ModeText.firstLines(message.text, count: 1))
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.s)
            .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .accessibilityValue(expanded ? "Expanded" : "Folded")
    }

    private func latestMessage(_ message: MxrConversationMessage) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                Text(senderName(message))
                    .mxFont(.heading)
                    .foregroundStyle(theme.text1)
                    .lineLimit(1)
                Spacer(minLength: MXSpace.s)
                Text(MXDate.received(message.date))
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .lineLimit(1)
            }
            Text(message.text)
                .mxFont(.reading)
                .foregroundStyle(theme.text1)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if let trimmed = message.trimmed_label, !trimmed.isEmpty {
                Text(trimmed)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
            }
            if !message.attachments.isEmpty {
                MailAttachmentList(message: message)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.l)
    }

    private func replyTrigger(_ conversation: MxrConversationData) -> ComposeTrigger {
        ComposeTrigger(kind: "reply", messageID: conversation.composer.reply_to_message_id, threadID: conversation.thread_id)
    }

    private func replyComposer(_ conversation: MxrConversationData) -> some View {
        MailReplyField(
            draft: reply,
            trigger: replyTrigger(conversation),
            focus: $replyFocused,
            placeholder: "Reply to \(firstName)…",
            isSending: isSending,
            expand: { expandReply(conversation) },
            send: { sendReply(conversation) }
        )
    }

    private func expandReply(_ conversation: MxrConversationData) {
        guard !isSending, let namespace = store.credentials?.cacheNamespace else { return }
        replyFocused = false
        Task { [draft = reply] in
            let trigger = await draft.expand(replyTrigger(conversation), store: store)
            guard let trigger, store.credentials?.cacheNamespace == namespace, !store.isSigningOut,
                  draft === reply, !isSending, currentThreadID == conversation.thread_id else { return }
            store.activeCompose = trigger
        }
    }

    @ViewBuilder
    private func ackArea(_ conversation: MxrConversationData) -> some View {
        if let ackProof, ackProof.threadID == conversation.thread_id {
            VStack(alignment: .leading, spacing: MXSpace.s) {
                Text(ackSentence(ackProof))
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: MXSpace.s) {
                    MXPrimaryButton("Send", glyph: .send) { sendAck(ackProof) }
                    MXQuietButton("Edit") { editAck(ackProof, conversation: conversation) }
                    MXQuietButton("Cancel", tone: .secondary) { self.ackProof = nil }
                }
            }
            .transition(.opacity)
        } else {
            Button {
                prepareAck(conversation)
            } label: {
                HStack(spacing: MXSpace.s) {
                    if isPreparingAck {
                        ProgressView().tint(theme.text2)
                    }
                    MXFilterChipLabel(title: "Got it", isOn: false)
                }
            }
            .buttonStyle(.plain)
            .disabled(isPreparingAck)
            .accessibilityHint("Shows the reply before it is sent")
        }
    }

    private func ackSentence(_ proof: PersonAckProof) -> String {
        let base = "Send \u{201C}\(proof.text)\u{201D} to \(proof.toName)"
        if let from = proof.from, !from.isEmpty {
            return "\(base) from \(from)"
        }
        return base
    }

    @ToolbarContentBuilder
    private var bottomBar: some ToolbarContent {
        ToolbarItemGroup(placement: .bottomBar) {
            if actions.canTriage, let threadID = currentThreadID {
                Button {
                    markDone(threadID: threadID)
                } label: {
                    Label("Done here", systemImage: MXGlyph.doneHere.systemName)
                        .labelStyle(.titleAndIcon)
                }
                .disabled(isSending)
                Spacer()
                if let replyTo = conversation?.composer.reply_to_message_id {
                    Button {
                        replyLater(messageID: replyTo, threadID: threadID)
                    } label: {
                        Label("Reply later", systemImage: MXGlyph.replyLater.systemName)
                            .labelStyle(.titleAndIcon)
                    }
                    .disabled(isSending)
                    Spacer()
                }
            }
            if actions.canTriage, conversation?.messages.last != nil {
                Button {
                    showsMakeTodo = true
                } label: {
                    Label("To do", systemImage: MXGlyph.todo.systemName)
                        .labelStyle(.titleAndIcon)
                }
                Spacer()
            }
            Menu {
                if let threadID = currentThreadID {
                    Button {
                        onNavigate(.thread(threadID: threadID))
                    } label: {
                        Label("Open full thread", systemImage: MXGlyph.inbox.systemName)
                    }
                }
                if actions.canTriage, let latest = conversation?.messages.last {
                    Button {
                        moveTarget = ModeMoveTarget(
                            messageID: latest.message_id,
                            senderLabel: senderName(latest),
                            subjectLabel: conversation?.subject ?? personName,
                            senderRule: false
                        )
                    } label: {
                        Label("Move email…", systemImage: MXGlyph.move.systemName)
                    }
                }
                if actions.canSend, let conversation {
                    Button {
                        expandReply(conversation)
                    } label: {
                        Label("Reply in full composer", systemImage: MXGlyph.expand.systemName)
                    }
                }
            } label: {
                MXIcon(.more, size: .toolbar)
            }
            .disabled(isSending)
            .accessibilityLabel("More")
        }
    }

    private func showPage(_ next: MxrPersonPageData) {
        if page?.conversation?.thread_id != next.conversation?.thread_id {
            guard !isSending else { return }
            Task { [reply] in await reply.save() }
            reply = MailReplyDraft()
            replyFocused = false
            ackProof = nil
            expandedEarlier = []
        }
        page = next
    }

    private func load() async {
        let requested = topicID
        if store.isSampleMode {
            if let row = sampleRow(topicID: requested) {
                showPage(SampleMailboxProvider.personPage(for: row))
                loadError = nil
            } else {
                loadError = "This person is not in the sample mail."
            }
            return
        }
        do {
            let loaded = try await store.api.fetchPersonPage(person: personKey, accountID: accountID, topicID: requested)
            guard requested == topicID else { return }
            withAnimation(reduceMotion ? .linear(duration: MXMotion.fast) : MXMotion.easeOut(duration: MXMotion.base)) {
                showPage(loaded)
            }
            loadError = nil
        } catch is CancellationError {
            return
        } catch {
            guard requested == topicID, page == nil else { return }
            loadError = error.localizedDescription
        }
    }

    private func sampleRow(topicID: String?) -> MxrMessagesRow? {
        let address = personKey.hasPrefix("person:") ? String(personKey.dropFirst("person:".count)) : personKey
        let data = store.messagesData
        let rows = (data?.your_turn ?? []) + (data?.pinned ?? []) + (data?.recent ?? []) + (data?.quiet ?? [])
        let match = rows.first { row in
            row.id == personKey || row.person?.id == address || row.primaryEmail.caseInsensitiveCompare(address) == .orderedSame
        } ?? deskRow(address: address)
        guard let match else { return nil }
        guard let topicID, let index = match.topics.firstIndex(where: { $0.thread_id == topicID }), index > 0 else {
            return match
        }
        var topics = match.topics
        let chosen = topics.remove(at: index)
        topics.insert(chosen, at: 0)
        return MxrMessagesRow(
            id: match.id,
            kind: match.kind,
            account_id: match.account_id,
            band: match.band,
            title: match.title,
            person: match.person,
            members: match.members,
            closeness: match.closeness,
            your_turn: match.your_turn,
            last_at: match.last_at,
            turn_since: match.turn_since,
            preview: match.preview,
            draft: match.draft,
            topics: topics,
            pace_label: match.pace_label,
            overdue: match.overdue,
            pinned: match.pinned,
            unread: match.unread,
            why: match.why
        )
    }

    private func deskRow(address: String) -> MxrMessagesRow? {
        guard let item = store.nowData?.people.rows.first(where: {
            $0.row.counterparty_email.caseInsensitiveCompare(address) == .orderedSame
        }) else { return nil }
        let desk = item.row
        return MxrMessagesRow(
            id: "person:\(desk.counterparty_email)",
            account_id: desk.account_id,
            band: "your_turn",
            title: desk.displayName,
            person: MxrPersonRef(id: desk.counterparty_email, name: desk.counterparty_name, addresses: [desk.counterparty_email]),
            your_turn: true,
            last_at: desk.since,
            preview: MxrMessagesPreview(kind: "latest", text: item.why, message_id: desk.message_id),
            topics: [
                MxrMessagesTopic(
                    account_id: desk.account_id,
                    thread_id: desk.thread_id,
                    subject: desk.subject,
                    last_at: desk.since,
                    message_ids: desk.message_ids,
                    reply_to_message_id: desk.message_id
                )
            ],
            overdue: desk.overdue,
            unread: desk.unread,
            why: desk.reason
        )
    }

    private func advance(after threadID: String) {
        guard !isSending, currentThreadID == threadID else { return }
        doneTopicIDs.insert(threadID)
        ackProof = nil
        guard let next = openTopics.first else {
            dismiss()
            return
        }
        withAnimation(reduceMotion ? .linear(duration: MXMotion.fast) : MXMotion.easeOut(duration: MXMotion.base)) {
            topicID = next.thread_id
        }
    }

    private func markDone(threadID: String) {
        let subject = conversation?.subject ?? personName
        let store = self.store
        Task { await store.markModeDone(mode: "messages", threadID: threadID, label: subject) }
        advance(after: threadID)
    }

    private func replyLater(messageID: String, threadID: String) {
        let subject = conversation?.subject ?? personName
        let actions = self.actions
        Task {
            if await actions.replyLater(messageID: messageID, label: subject) {
                advance(after: threadID)
            }
        }
    }

    private func prepareAck(_ conversation: MxrConversationData) {
        let name = personName
        let fromAddress = store.account(for: conversation.account_id)?.email
        if store.isSampleMode {
            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                ackProof = PersonAckProof(
                    threadID: conversation.thread_id,
                    text: "Got it, thanks.",
                    toName: name,
                    from: fromAddress,
                    previewToken: nil
                )
            }
            return
        }
        isPreparingAck = true
        let store = self.store
        Task {
            defer { isPreparingAck = false }
            do {
                let plan = try await store.api.ackPerson(threadID: conversation.thread_id, dryRun: true)
                let recipients = plan.to.map(\.displayName).joined(separator: ", ")
                withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                    ackProof = PersonAckProof(
                        threadID: conversation.thread_id,
                        text: plan.text,
                        toName: recipients.isEmpty ? name : recipients,
                        from: plan.from.isEmpty ? fromAddress : plan.from,
                        previewToken: plan.preview_token
                    )
                }
            } catch {
                ModeActions(store: store).failed("Could not prepare Got it for \(name).")
            }
        }
    }

    private func sendAck(_ proof: PersonAckProof) {
        MXHaptics.shared.sendPressed()
        let store = self.store
        let actions = self.actions
        let snapshot = store.markThreadRepliedOptimistically(threadID: proof.threadID)
        ModeUndoSend.hold(
            store: store,
            seconds: max(store.undoSendSeconds, 0),
            label: "Sending to \(proof.toName)",
            onCancel: {
                store.restoreReplySnapshot(snapshot)
            }
        ) {
            if store.isSampleMode {
                actions.toast("Sent to \(proof.toName): \(proof.text)", glyph: MXGlyph.send.systemName)
                return
            }
            do {
                _ = try await store.api.ackPerson(threadID: proof.threadID, dryRun: false, previewToken: proof.previewToken)
                actions.toast("Sent to \(proof.toName): \(proof.text)", glyph: MXGlyph.send.systemName)
                await store.refreshAfterSend(threadID: proof.threadID)
            } catch {
                store.restoreReplySnapshot(snapshot)
                actions.failed("Could not send to \(proof.toName).")
            }
        }
        advance(after: proof.threadID)
    }

    private func editAck(_ proof: PersonAckProof, conversation: MxrConversationData) {
        ackProof = nil
        reply.update(proof.text, for: replyTrigger(conversation), store: store)
        replyFocused = true
    }

    private func sendReply(_ conversation: MxrConversationData) {
        guard let model = reply.model, model.threadID == conversation.thread_id, !isSending, !reply.isStarting,
              !reply.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        guard !model.allRecipients.isEmpty, model.allRecipients.allSatisfy(ComposeAddress.isValid),
              model.uploadingCount == 0, model.failedAttachments.isEmpty else {
            expandReply(conversation)
            return
        }
        MXHaptics.shared.sendPressed()
        replyFocused = false
        reply.error = nil
        isSending = true
        Task { [draft = reply] in
            defer { isSending = false }
            do {
                if store.isSampleMode {
                    await model.discard()
                    guard draft === reply, model.profile?.store === store, currentThreadID == conversation.thread_id else { return }
                    holdSampleReply(conversation)
                } else {
                    let report = try await model.safetyCheck()
                    guard draft === reply, model.profile?.store === store, currentThreadID == conversation.thread_id else { return }
                    if report.blocked || !report.warnings.isEmpty {
                        let trigger = await draft.expand(ComposeTrigger(
                            kind: model.kind,
                            messageID: model.replyToMessageID,
                            threadID: conversation.thread_id,
                            draftID: model.draftID
                        ), store: store)
                        guard let trigger, draft === reply, model.profile?.store === store, currentThreadID == conversation.thread_id else { return }
                        store.activeCompose = trigger
                        return
                    }
                    try await model.deliver(overrideToken: nil, sendAt: nil, doneHere: false)
                }
                guard draft === reply, model.profile?.store === store else { return }
                reply = MailReplyDraft()
                isSending = false
                advance(after: conversation.thread_id)
            } catch {
                MXHaptics.shared.failure()
                draft.error = error.localizedDescription
            }
        }
    }

    private func holdSampleReply(_ conversation: MxrConversationData) {
        let store = self.store
        let name = personName
        let actions = self.actions
        let snapshot = store.markThreadRepliedOptimistically(threadID: conversation.thread_id)
        ModeUndoSend.hold(
            store: store,
            seconds: max(store.undoSendSeconds, 0),
            label: "Sending to \(name)",
            onCancel: { store.restoreReplySnapshot(snapshot) }
        ) {
            actions.toast("Sent to \(name)", glyph: MXGlyph.send.systemName)
            await store.refreshAfterSend(threadID: conversation.thread_id)
        }
    }
}
