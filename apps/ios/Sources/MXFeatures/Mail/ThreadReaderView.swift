import QuickLook
import SwiftUI
import UIKit

public struct ThreadReaderView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var systemOpenURL
    @Environment(\.mxReducesMotion) private var reduceMotion

    private let onNavigate: (AppRoute) -> Void

    @State private var threadIDs: [String]
    @State private var position: Int
    @State private var currentThreadID: String
    @State private var response: MxrThreadResponse?
    @State private var loadError: String?
    @State private var modes: MxrThreadModes?
    @State private var expandedIDs: Set<String> = []
    @State private var gistOpen = true
    @State private var starOverride: Bool?
    @State private var isActing = false
    @State private var scrollTarget: String?
    @State private var showsSnooze = false
    @State private var todoTarget: ThreadTodoTarget?
    @State private var moveTarget: ThreadMoveTarget?
    @State private var safariItem: MailURLItem?
    @State private var advanceOffset: CGFloat = 0
    @State private var advanceOpacity: Double = 1
    @State private var replyText = ""
    @State private var replyTail = ""
    @State private var replyModel: ComposeModel?
    @State private var replyProof: ComposeProof?
    @State private var replyError: String?
    @State private var isSendingReply = false
    @State private var showsLabels = false
    @State private var showsSource = false
    @State private var blockTarget: ThreadBlockTarget?
    @State private var labelOverride: Set<String>?
    @FocusState private var replyFocused: Bool

    private static let topID = "thread.top"

    public init(threadID: String, listThreadIDs: [String], initialIndex: Int, onNavigate: @escaping (AppRoute) -> Void) {
        var list = listThreadIDs.isEmpty ? [threadID] : listThreadIDs
        let start: Int
        if list.indices.contains(initialIndex), list[initialIndex] == threadID {
            start = initialIndex
        } else if let found = list.firstIndex(of: threadID) {
            start = found
        } else {
            let at = min(max(initialIndex, 0), list.count)
            list.insert(threadID, at: at)
            start = at
        }
        self.onNavigate = onNavigate
        self._threadIDs = State(initialValue: list)
        self._position = State(initialValue: start)
        self._currentThreadID = State(initialValue: threadID)
    }

    private var messages: [MxrMessageRow] {
        guard let response else { return [] }
        return response.messages.sorted { $0.date < $1.date }
    }

    private var subject: String {
        if let response, !response.thread.subject.isEmpty { return response.thread.subject }
        if let latest = messages.last, !latest.subject.isEmpty { return latest.subject }
        return "No subject"
    }

    private var myEmail: String? {
        let accountID = response?.thread.account_id ?? messages.last?.account_id ?? ""
        return store.account(for: accountID)?.email.lowercased()
    }

    private var isStarred: Bool {
        starOverride ?? messages.contains(where: \.starred)
    }

    private var currentMode: String {
        modes?.modes.first?.mode ?? "inbox"
    }

    private var threadAccountID: String {
        response?.thread.account_id ?? messages.last?.account_id ?? ""
    }

    private var appliedLabels: Set<String> {
        if let labelOverride { return labelOverride }
        return Set(messages.flatMap(\.labels).filter { $0.kind == "user" }.map(\.name))
    }

    private var bodiesByID: [String: MxrMessageBody] {
        guard let response else { return [:] }
        return Dictionary(response.bodies.map { ($0.message_id, $0) }, uniquingKeysWith: { first, _ in first })
    }

    private var blockCandidate: MxrMessageRow? {
        let me = myEmail
        return messages.last(where: { ThreadPeople.email($0).lowercased() != me })
    }

    public var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if response != nil {
                        content
                    } else if let loadError {
                        MXErrorState(
                            title: "This conversation did not open.",
                            stillWorks: "Your lists are still here.",
                            fixTitle: "Try again",
                            onFix: { Task { await load() } },
                            details: loadError
                        )
                        .padding(.horizontal, -MXSpace.pageX)
                    } else {
                        ProgressView()
                            .tint(theme.text3)
                            .frame(maxWidth: .infinity, minHeight: 200)
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.readerTop)
                .padding(.bottom, 120)
                .modifier(MailAdvanceModifier(offset: advanceOffset, opacity: advanceOpacity))
            }
            .scrollDismissesKeyboard(.interactively)
            .onChange(of: scrollTarget) { _, target in
                guard let target else { return }
                proxy.scrollTo(target, anchor: .top)
                scrollTarget = nil
            }
        }
        .environment(\.openURL, OpenURLAction { url in
            MainActor.assumeIsolated { route(url) ? .handled : .systemAction }
        })
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { topToolbar }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if response != nil && !replyFocused {
                actionPill
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(toggleAnimation, value: replyFocused)
        .task(id: currentThreadID) {
            await load()
        }
        .onChange(of: store.mailRevision) { _, _ in
            Task { await refreshInPlace() }
        }
        .onChange(of: replyText) { _, text in
            replyTextChanged(text)
        }
        .onChange(of: store.activeCompose == nil) { _, closed in
            guard closed else { return }
            resetReply()
            Task {
                try? await Task.sleep(for: .milliseconds(400))
                await prepareReplyDraft()
            }
        }
        .onDisappear {
            if let replyModel {
                Task { await replyModel.saveNow() }
            }
        }
        .sheet(isPresented: $showsSnooze) {
            SnoozeScheduleSheet(title: "When should this come back?", actionLabel: "Snooze") { date, label in
                Task { await snooze(until: date, label: label) }
            }
        }
        .sheet(item: $todoTarget) { target in
            MakeTodoSheet(messageID: target.messageID, suggestedTitle: target.title)
        }
        .sheet(item: $moveTarget) { target in
            MoveToModeSheet(
                messageID: target.messageID,
                senderLabel: target.senderLabel,
                subjectLabel: target.subjectLabel,
                initialSenderRule: target.senderRule
            ) { mode in
                guard mode != target.fromMode else { return }
                store.removeThreadsFromMailboxes([target.threadID])
                Task { await advanceAfterAction() }
            }
        }
        .sheet(item: $safariItem) { link in
            SafariSheetView(url: link.url)
                .ignoresSafeArea()
        }
        .sheet(item: $replyProof) { item in
            replyProofSheet(item)
        }
        .sheet(isPresented: $showsLabels) {
            ThreadLabelsSheet(
                messageIDs: messages.map(\.id),
                accountID: threadAccountID,
                initial: appliedLabels
            ) { applied in
                labelOverride = applied
            }
        }
        .sheet(isPresented: $showsSource) {
            ThreadSourceSheet(subject: subject, messages: messages, bodies: bodiesByID)
        }
        .sheet(item: $blockTarget) { target in
            MXProofSheet(
                title: "Block \(target.name)?",
                explanation: "The screener blocks new mail from this address.",
                items: [MXProofItem(id: target.email, primary: target.name, secondary: target.email)],
                applyTitle: "Block sender",
                isApplying: isActing,
                onApply: {
                    Task { await block(target) }
                },
                onCancel: { blockTarget = nil }
            )
        }
    }

    @ViewBuilder
    private var content: some View {
        let rows = messages
        header(rows)
            .id(Self.topID)
        if rows.count >= 3, let summary = response?.summary, !summary.displayText.isEmpty {
            gist(summary)
                .padding(.top, MXSpace.l)
        }
        if rows.count > 1 {
            MXHairline(strong: true)
                .padding(.top, MXSpace.l)
        }
        ForEach(rows.dropLast(), id: \.id) { row in
            if expandedIDs.contains(row.id) {
                ThreadMessageCard(
                    row: row,
                    content: response?.body(for: row.id),
                    myEmail: myEmail,
                    onOpenURL: openFromCanvas,
                    onFold: { withAnimation(toggleAnimation) { _ = expandedIDs.remove(row.id) } },
                    onOpenSender: { openSender(row) }
                )
                .id(row.id)
                .padding(.vertical, MXSpace.l)
            } else {
                foldedRow(row)
                    .id(row.id)
            }
            MXHairline()
        }
        if let latest = rows.last {
            ThreadMessageCard(
                row: latest,
                content: response?.body(for: latest.id),
                myEmail: myEmail,
                onOpenURL: openFromCanvas,
                onFold: nil,
                onOpenSender: { openSender(latest) }
            )
            .id(latest.id)
            .padding(.top, MXSpace.l)
            whyHere(latest)
                .padding(.top, MXSpace.xl)
            quickReply(latest)
                .padding(.top, MXSpace.l)
        }
    }

    private func header(_ rows: [MxrMessageRow]) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            Text(subject)
                .mxFont(.display)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            if !rows.isEmpty {
                Text(relationshipLine(rows))
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .simultaneousGesture(
            DragGesture(minimumDistance: 24)
                .onEnded { value in
                    let dx = value.translation.width
                    let dy = value.translation.height
                    guard abs(dx) > 60, abs(dx) > abs(dy) * 1.5 else { return }
                    Task { await step(dx < 0 ? 1 : -1) }
                }
        )
        .accessibilityAction(named: "Next conversation") { Task { await step(1) } }
        .accessibilityAction(named: "Previous conversation") { Task { await step(-1) } }
    }

    private func gist(_ summary: MxrThreadSummary) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(toggleAnimation) { gistOpen.toggle() }
            } label: {
                HStack {
                    MXModelMark(summary.provenance?.lowercased() == "cloud" ? .cloud : .local)
                    Spacer()
                    MXIcon(gistOpen ? .up : .down, size: .meta)
                        .foregroundStyle(theme.text3)
                }
                .frame(minHeight: MXHit.min)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(gistOpen ? "Hide the summary" : "Show the summary")
            if gistOpen {
                Text(summary.displayText)
                    .mxFont(.reading)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.bottom, MXSpace.m)
            }
        }
        .padding(.horizontal, MXSpace.m)
        .background(theme.inkLamp, in: RoundedRectangle(cornerRadius: MXRadius.control))
        .overlay(RoundedRectangle(cornerRadius: MXRadius.control).stroke(theme.rule, lineWidth: 1))
    }

    private func foldedRow(_ row: MxrMessageRow) -> some View {
        Button {
            withAnimation(toggleAnimation) { _ = expandedIDs.insert(row.id) }
        } label: {
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                HStack(spacing: MXSpace.s) {
                    Text(row.sender)
                        .mxFont(row.unread ? .bodyStrong : .body)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                    Text(MXDate.received(row.date))
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .lineLimit(1)
                    Spacer(minLength: MXSpace.s)
                    MXIcon(.chevronRight, size: .meta)
                        .foregroundStyle(theme.text3)
                }
                if !row.snippet.isEmpty {
                    Text(row.snippet)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .lineLimit(1)
                }
            }
            .padding(.vertical, MXSpace.s)
            .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityHint("Shows the whole message")
    }

    private func whyHere(_ latest: MxrMessageRow) -> some View {
        let membership = modes?.modes.first
        let glyph = membership.map { MailMode.glyph($0.mode) } ?? .inbox
        let reason: String
        if let membership {
            reason = MailText.reasonPhrase(membership.reason.isEmpty ? "it belongs in \(membership.name)" : membership.reason)
        } else {
            reason = "arrived in Inbox"
        }
        let details: String? = membership.flatMap { $0.also_in.isEmpty ? nil : "Also in \($0.also_in)" }
        return MXWhyHereLine(
            modeGlyph: glyph,
            reason: reason,
            details: details,
            onMoveEmail: { openMove(latest, senderRule: false) },
            onMoveSender: { openMove(latest, senderRule: true) }
        )
    }

    private func quickReply(_ latest: MxrMessageRow) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            HStack(spacing: MXSpace.s) {
                Text(replyRecipientLine(latest))
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .lineLimit(1)
                Spacer(minLength: MXSpace.s)
                Button {
                    Task { await openCompose(kind: replyModel?.kind ?? replyKind(latest)) }
                } label: {
                    MXIcon(.attachment, size: .meta)
                        .foregroundStyle(theme.text2)
                        .frame(width: MXHit.min, height: MXHit.min)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(replyModel?.isStarting == true || isSendingReply)
                .accessibilityLabel("Attach files in full composer")
                Button {
                    Task { await openCompose(kind: replyModel?.kind ?? replyKind(latest)) }
                } label: {
                    MXIcon(.expand, size: .meta)
                        .foregroundStyle(theme.text2)
                        .frame(width: MXHit.min, height: MXHit.min)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(replyModel?.isStarting == true || isSendingReply)
                .accessibilityLabel("Open the reply in full")
            }
            TextField(replyPlaceholder(latest), text: $replyText, axis: .vertical)
                .mxFont(.reading)
                .foregroundStyle(theme.text1)
                .lineLimit(2...10)
                .focused($replyFocused)
                .disabled(isSendingReply)
            if let status = replyStatus {
                Text(status)
                    .mxFont(.meta)
                    .foregroundStyle(replyError != nil ? theme.danger : theme.text3)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !replyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                HStack {
                    Spacer()
                    Button {
                        Task { await sendReply() }
                    } label: {
                        HStack(spacing: MXSpace.xs) {
                            if isSendingReply {
                                ProgressView()
                                    .tint(theme.onSignal)
                            } else {
                                MXIcon(.send, size: .meta)
                            }
                            Text("Send")
                        }
                    }
                    .buttonStyle(.mxPrimary)
                    .disabled(isSendingReply || replyModel == nil || replyModel?.isStarting == true)
                }
            }
        }
        .padding(.leading, MXSpace.m + MXSize.landingLine)
        .padding(.trailing, MXSpace.xs)
        .padding(.vertical, MXSpace.s)
        .background(theme.inkLamp)
        .overlay(alignment: .leading) {
            Rectangle()
                .fill(theme.signal)
                .frame(width: MXSize.landingLine)
        }
    }

    private var replyStatus: String? {
        if let replyError { return replyError }
        if let replyModel {
            if replyModel.isStarting { return "Starting the reply." }
            if let saveError = replyModel.saveError { return saveError }
        }
        return nil
    }

    private func replyProofSheet(_ item: ComposeProof) -> some View {
        let warnings: [MxrSafetyWarning]
        let token: String?
        if case .safety(let report) = item.kind {
            warnings = report.warnings
            token = report.override_safety_token
        } else {
            warnings = []
            token = nil
        }
        return MXProofSheet(
            title: "Check before sending",
            explanation: "Safety Check found \(MailText.plural(warnings.count, "thing")) to look at.",
            items: warnings.map { MXProofItem(id: $0.id, primary: MailText.safetyKind($0.kind), secondary: $0.message) },
            applyTitle: "Send anyway",
            isApplying: isSendingReply,
            collapsedCount: 6,
            onApply: {
                guard let model = replyModel else {
                    replyProof = nil
                    return
                }
                Task { await deliverReply(model, overrideToken: token) }
            },
            onCancel: { replyProof = nil }
        )
    }

    @ToolbarContentBuilder
    private var topToolbar: some ToolbarContent {
        ToolbarItem(placement: .principal) {
            if threadIDs.count > 1 {
                Text("\(position + 1) of \(threadIDs.count)")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .monospacedDigit()
            }
        }
        ToolbarItemGroup(placement: .topBarTrailing) {
            Button {
                Task { await step(-1) }
            } label: {
                MXIcon(.up, size: .toolbar)
            }
            .disabled(position <= 0 || isActing)
            .accessibilityLabel("Previous conversation")
            Button {
                Task { await step(1) }
            } label: {
                MXIcon(.down, size: .toolbar)
            }
            .disabled(position >= threadIDs.count - 1 || isActing)
            .accessibilityLabel("Next conversation")
            Menu {
                Button {
                    Task { await toggleStar() }
                } label: {
                    Label(isStarred ? "Unstar" : "Star", systemImage: (isStarred ? MXGlyph.starred : MXGlyph.star).systemName)
                }
                Button {
                    Task { await markUnread() }
                } label: {
                    Label("Mark unread", systemImage: MXGlyph.unread.systemName)
                }
                Divider()
                Button {
                    printThread()
                } label: {
                    Label("Print", systemImage: MXGlyph.print.systemName)
                }
                Button {
                    showsSource = true
                } label: {
                    Label("Show original source", systemImage: MXGlyph.source.systemName)
                }
                Divider()
                if let candidate = blockCandidate {
                    Button(role: .destructive) {
                        blockTarget = ThreadBlockTarget(
                            accountID: candidate.account_id,
                            email: ThreadPeople.email(candidate),
                            name: candidate.sender
                        )
                    } label: {
                        Label("Block sender", systemImage: MXGlyph.block.systemName)
                    }
                }
                Button(role: .destructive) {
                    Task { await trash() }
                } label: {
                    Label("Trash", systemImage: MXGlyph.trash.systemName)
                }
            } label: {
                MXIcon(.more, size: .toolbar)
            }
            .disabled(response == nil || isActing)
            .accessibilityLabel("More")
        }
    }

    private var actionPill: some View {
        GlassEffectContainer(spacing: MXSpace.s) {
            HStack(spacing: 0) {
                Menu {
                    Button {
                        Task { await openCompose(kind: "reply_all") }
                    } label: {
                        Label("Reply all", systemImage: MXGlyph.replyAll.systemName)
                    }
                    Button {
                        Task { await openCompose(kind: "forward") }
                    } label: {
                        Label("Forward", systemImage: MXGlyph.forward.systemName)
                    }
                } label: {
                    pillLabel("Reply", glyph: .reply)
                } primaryAction: {
                    Task { await openCompose(kind: "reply") }
                }
                .accessibilityHint("Long press for Reply all and Forward")
                .accessibilityIdentifier("reader.reply")

                Button {
                    showsSnooze = true
                } label: {
                    pillLabel("Later", glyph: .snooze)
                }
                .accessibilityHint("Snooze until a time you pick")
                .accessibilityIdentifier("reader.later")

                Button {
                    Task { await doneHere() }
                } label: {
                    pillLabel("Done", glyph: .doneHere)
                }
                .accessibilityIdentifier("reader.done")

                Menu {
                    Button {
                        Task { await replyLater() }
                    } label: {
                        Label("Reply later", systemImage: MXGlyph.replyLater.systemName)
                    }
                    Button {
                        openTodo()
                    } label: {
                        Label("Make a to do", systemImage: MXGlyph.todo.systemName)
                    }
                    Button {
                        if let latest = messages.last { openMove(latest, senderRule: false) }
                    } label: {
                        Label("Move", systemImage: MXGlyph.move.systemName)
                    }
                    Button {
                        showsLabels = true
                    } label: {
                        Label("Labels", systemImage: MXGlyph.label.systemName)
                    }
                } label: {
                    pillLabel("More", glyph: .more)
                }
                .accessibilityIdentifier("reader.more")
            }
            .buttonStyle(.plain)
            .disabled(isActing)
            .padding(.horizontal, MXSpace.xs)
            .glassEffect(.regular.interactive(), in: Capsule())
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.s)
        .padding(.bottom, MXSpace.xs)
    }

    private func pillLabel(_ title: String, glyph: MXGlyph) -> some View {
        VStack(spacing: 2) {
            MXIcon(glyph, size: .row)
            Text(title)
                .mxFont(.meta, weight: 600, mono: false)
        }
        .foregroundStyle(theme.text1)
        .frame(maxWidth: .infinity, minHeight: 56)
        .contentShape(Rectangle())
    }

    private var toggleAnimation: Animation {
        reduceMotion ? .linear(duration: MXMotion.fast) : MXMotion.easeOut(duration: MXMotion.base)
    }

    private func relationshipLine(_ rows: [MxrMessageRow]) -> String {
        let me = myEmail
        var names: [String] = []
        for row in rows {
            let people = [MxrAddress(name: row.sender, email: ThreadPeople.email(row))] + row.to + row.cc
            for person in people where person.email.lowercased() != me {
                let name = ThreadPeople.firstName(person.displayName)
                if !name.isEmpty, !names.contains(name) { names.append(name) }
            }
        }
        let who: String
        switch names.count {
        case 0: who = "Only you"
        case 1: who = "You and \(names[0])"
        case 2: who = "You, \(names[0]) and \(names[1])"
        default: who = "You, \(names[0]) and \(names.count - 1) others"
        }
        var line = "\(who): \(MailText.plural(rows.count, "email"))"
        if let me, let latest = rows.last, ThreadPeople.email(latest).lowercased() != me {
            let since = Calendar.current.isDateInToday(latest.date)
                ? MXDate.time(latest.date)
                : latest.date.formatted(.dateTime.weekday(.abbreviated))
            line += " · your turn since \(since)"
        }
        return line
    }

    private func replyKind(_ latest: MxrMessageRow) -> String {
        let me = myEmail
        let people = [ThreadPeople.email(latest)] + (latest.to + latest.cc).map(\.email)
        let others = Set(people.map { $0.lowercased() }).filter { !$0.isEmpty && $0 != me }
        return others.count > 1 ? "reply_all" : "reply"
    }

    private func replyRecipientLine(_ latest: MxrMessageRow) -> String {
        if let replyModel, !replyModel.isStarting, !replyModel.allRecipients.isEmpty {
            let names = replyModel.allRecipients.map { ThreadPeople.firstName(ComposeAddress.bare($0)) }
            return "To \(ThreadPeople.list(names))"
        }
        if replyKind(latest) == "reply_all" {
            return "To everyone on this conversation"
        }
        return "To \(latest.sender)"
    }

    private func replyPlaceholder(_ latest: MxrMessageRow) -> String {
        replyKind(latest) == "reply_all" ? "Reply to all…" : "Reply to \(ThreadPeople.firstName(latest.sender))…"
    }

    private func route(_ url: URL) -> Bool {
        if let address = MailText.addressFromMailto(url) {
            store.activeCompose = ComposeTrigger(kind: "new", initialTo: address)
            return true
        }
        if let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" {
            safariItem = MailURLItem(url: url)
            return true
        }
        return false
    }

    private func openSender(_ row: MxrMessageRow) {
        onNavigate(.sender(email: ThreadPeople.email(row), accountID: row.account_id, name: row.sender))
    }

    private func openFromCanvas(_ url: URL) {
        if !route(url) {
            systemOpenURL(url)
        }
    }

    private func load() async {
        let threadID = currentThreadID
        loadError = nil
        let fetched = await store.loadThread(threadID: threadID)
        guard threadID == currentThreadID else { return }
        guard let fetched else {
            loadError = store.isOffline
                ? "This conversation is not saved on this phone yet. It opens when the server is back."
                : "The server did not return this conversation."
            return
        }
        response = fetched
        let sorted = fetched.messages.sorted { $0.date < $1.date }
        expandedIDs = Set(sorted.suffix(1).map(\.id))
        if sorted.count > 3, let latest = sorted.last {
            scrollTarget = latest.id
        }
        await markSeen(sorted, threadID: threadID)
        await prepareReplyDraft()
        await loadModes(threadID)
    }

    private func refreshInPlace() async {
        guard response != nil else { return }
        let threadID = currentThreadID
        guard let fetched = await store.loadThread(threadID: threadID) else { return }
        guard threadID == currentThreadID else { return }
        let previousLatest = messages.last?.id
        response = fetched
        let sorted = fetched.messages.sorted { $0.date < $1.date }
        if let latest = sorted.last, latest.id != previousLatest {
            expandedIDs.insert(latest.id)
        }
        await loadModes(threadID)
    }

    private func markSeen(_ rows: [MxrMessageRow], threadID: String) async {
        let unread = rows.filter(\.unread).map(\.id)
        guard !unread.isEmpty else { return }
        store.setThreadReadLocally(threadID, read: true)
        guard !store.isSampleMode else { return }
        _ = try? await store.api.mutateRead(messageIDs: unread, read: true)
    }

    private func loadModes(_ threadID: String) async {
        guard !store.isSampleMode else { return }
        let fetched = try? await store.api.fetchThreadModes(threadID: threadID)
        guard threadID == currentThreadID else { return }
        modes = fetched
    }

    private func step(_ delta: Int) async {
        let target = position + delta
        guard threadIDs.indices.contains(target), !isActing else { return }
        await move(to: target, in: threadIDs, forward: delta > 0)
    }

    private func advanceAfterAction() async {
        let current = position
        var remaining = threadIDs
        if remaining.indices.contains(current) { remaining.remove(at: current) }
        let target: Int?
        switch store.afterAction {
        case .nextItem: target = current
        case .previousItem: target = current - 1
        case .backToList: target = nil
        }
        guard let target, remaining.indices.contains(target) else {
            threadIDs = remaining
            dismiss()
            return
        }
        await move(to: target, in: remaining, forward: store.afterAction != .previousItem)
    }

    private func move(to target: Int, in list: [String], forward: Bool) async {
        if let replyModel {
            await replyModel.saveNow()
        }
        let animator = MailAdvanceAnimator(reduceMotion: reduceMotion)
        await animator.run(offset: $advanceOffset, opacity: $advanceOpacity, forward: forward) {
            threadIDs = list
            position = target
            currentThreadID = list[target]
            response = nil
            loadError = nil
            modes = nil
            expandedIDs = []
            starOverride = nil
            labelOverride = nil
            gistOpen = true
            resetReply()
            store.litRowID = list[target]
            scrollTarget = Self.topID
        }
    }

    private func doneHere() async {
        guard !isActing, response != nil else { return }
        isActing = true
        defer { isActing = false }
        await store.archiveMessages(messages.map(\.id), threadID: currentThreadID, label: subject)
        await advanceAfterAction()
    }

    private func snooze(until date: Date, label: String) async {
        guard !isActing, let latest = messages.last else { return }
        isActing = true
        defer { isActing = false }
        await store.snooze(messageID: latest.id, threadID: currentThreadID, until: MailText.iso(date), label: label)
        await advanceAfterAction()
    }

    private func trash() async {
        guard !isActing, response != nil else { return }
        isActing = true
        defer { isActing = false }
        await store.trashMessages(messages.map(\.id), threadID: currentThreadID, label: subject)
        await advanceAfterAction()
    }

    private func printThread() {
        guard !messages.isEmpty else { return }
        if !ThreadPrinter.present(subject: subject, messages: messages, bodies: bodiesByID) {
            MXHaptics.shared.failure()
            store.showToast(UndoToastState(message: "Printing is not available on this phone.", glyphName: MXGlyph.warning.systemName, canUndo: false))
        }
    }

    private func block(_ target: ThreadBlockTarget) async {
        guard !isActing else { return }
        isActing = true
        await store.blockSender(accountID: target.accountID, senderEmail: target.email, label: target.name)
        isActing = false
        blockTarget = nil
    }

    private func toggleStar() async {
        guard let latest = messages.last else { return }
        let next = !isStarred
        let ids = next ? [latest.id] : {
            let starred = messages.filter(\.starred).map(\.id)
            return starred.isEmpty ? [latest.id] : starred
        }()
        starOverride = next
        await store.toggleStar(messageIDs: ids, starred: next)
    }

    private func markUnread() async {
        guard let latest = messages.last else { return }
        store.setThreadReadLocally(currentThreadID, read: false)
        await store.toggleRead(messageIDs: [latest.id], read: false)
        dismiss()
    }

    private func replyLater() async {
        guard let latest = messages.last else { return }
        let label = subject
        if store.isSampleMode {
            store.showToast(UndoToastState(message: "Reply later: \(label)", glyphName: MXGlyph.replyLater.systemName, canUndo: false))
            return
        }
        let messageID = latest.id
        let appStore = store
        do {
            try await appStore.api.setReplyLater(messageID: messageID, flag: true)
            appStore.showToast(UndoToastState(message: "Reply later: \(label)", glyphName: MXGlyph.replyLater.systemName) { [weak appStore] in
                guard let appStore else { return }
                try? await appStore.api.setReplyLater(messageID: messageID, flag: false)
                await appStore.refreshSecondaryModes()
            })
            await store.refreshSecondaryModes()
        } catch {
            MXHaptics.shared.failure()
            store.showToast(UndoToastState(message: "Could not set Reply later. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
        }
    }

    private func openTodo() {
        guard let latest = messages.last else { return }
        todoTarget = ThreadTodoTarget(messageID: latest.id, title: subject)
    }

    private func openMove(_ latest: MxrMessageRow, senderRule: Bool) {
        moveTarget = ThreadMoveTarget(
            threadID: currentThreadID,
            messageID: latest.id,
            senderLabel: latest.sender,
            subjectLabel: subject,
            senderRule: senderRule,
            fromMode: currentMode
        )
    }

    private func openCompose(kind: String) async {
        guard let latest = messages.last else { return }
        let threadID = currentThreadID
        let pendingBody = replyModel == nil ? replyText.trimmingCharacters(in: .whitespacesAndNewlines) : ""
        if let replyModel {
            await replyModel.saveNow()
        }
        replyFocused = false
        resetReply()
        store.activeCompose = ComposeTrigger(
            kind: kind,
            messageID: latest.id,
            threadID: threadID,
            initialBody: pendingBody.isEmpty ? nil : pendingBody
        )
    }

    private func resetReply() {
        replyModel = nil
        replyTail = ""
        replyError = nil
        replyProof = nil
        replyText = ""
    }

    private func composedBody(_ text: String) -> String {
        replyTail.isEmpty ? text : text + "\n\n" + replyTail
    }

    private func replyTextChanged(_ text: String) {
        replyError = nil
        if let replyModel {
            guard replyModel.hasStarted, !replyModel.isStarting else { return }
            replyModel.body = composedBody(text)
            replyModel.scheduleSave()
        } else if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            Task { await startReply() }
        }
    }

    private func prepareReplyDraft() async {
        guard replyModel == nil, store.activeCompose == nil, let creds = store.credentials else { return }
        let threadID = currentThreadID
        guard await store.cache.loadLocalDraft(forThread: threadID, namespace: creds.cacheNamespace) != nil else { return }
        guard threadID == currentThreadID, replyModel == nil, store.activeCompose == nil else { return }
        await startReply()
    }

    private func startReply() async {
        guard replyModel == nil, let latest = messages.last else { return }
        let threadID = currentThreadID
        let model = ComposeModel()
        replyModel = model
        let typed = replyText
        await model.start(
            trigger: ComposeTrigger(
                kind: replyKind(latest),
                messageID: latest.id,
                threadID: threadID,
                initialBody: typed.isEmpty ? nil : typed
            ),
            store: store
        )
        guard replyModel === model, threadID == currentThreadID else { return }
        if model.startedFromDraft {
            replyTail = ""
            if typed.isEmpty {
                replyText = model.body
            } else {
                model.body = replyText
                model.scheduleSave()
            }
            return
        }
        var serverBody = model.body
        if !typed.isEmpty, serverBody.hasPrefix(typed) {
            serverBody.removeFirst(typed.count)
        }
        replyTail = String(serverBody.drop(while: \.isNewline))
        model.body = composedBody(replyText)
        model.scheduleSave()
    }

    private func sendReply() async {
        guard let model = replyModel, !isSendingReply, !model.isStarting else { return }
        MXHaptics.shared.sendPressed()
        replyError = nil
        let recipients = model.allRecipients
        guard !recipients.isEmpty else {
            replyError = "This reply has no recipient. Open it in full to add one."
            return
        }
        if let bad = recipients.first(where: { !ComposeAddress.isValid($0) }) {
            replyError = "\(bad) is not a valid address."
            return
        }
        if store.isSampleMode {
            await model.discard()
            replyFocused = false
            resetReply()
            store.showToast(UndoToastState(message: "Sample mail: nothing was sent.", glyphName: MXGlyph.send.systemName, canUndo: false))
            return
        }
        isSendingReply = true
        defer { isSendingReply = false }
        do {
            let report = try await model.safetyCheck()
            if report.blocked {
                throw ComposeError.blocked(report.warnings.map(\.message))
            }
            if !report.warnings.isEmpty {
                replyProof = ComposeProof(kind: .safety(report), pending: PendingSend(sendAt: nil, doneHere: false))
                return
            }
        } catch {
            MXHaptics.shared.failure()
            replyError = error.localizedDescription
            return
        }
        await deliverReply(model, overrideToken: nil)
    }

    private func deliverReply(_ model: ComposeModel, overrideToken: String?) async {
        isSendingReply = true
        defer { isSendingReply = false }
        do {
            try await model.deliver(overrideToken: overrideToken, sendAt: nil, doneHere: false)
            replyFocused = false
            resetReply()
        } catch {
            replyProof = nil
            MXHaptics.shared.failure()
            replyError = error.localizedDescription
        }
    }
}

private struct ThreadMessageCard: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    let row: MxrMessageRow
    let content: MxrMessageBody?
    let myEmail: String?
    let onOpenURL: (URL) -> Void
    let onFold: (() -> Void)?
    var onOpenSender: (() -> Void)? = nil

    @State private var analysis: EmailHTMLAnalysis?
    @State private var showsQuoted = false
    @State private var showsSignature = false
    @State private var imagesOnce = false
    @State private var showsShield = false
    @State private var showsLongDate = false
    @State private var canvasHeight: CGFloat = 320
    @State private var busyAttachmentID: String?
    @State private var previewURL: URL?
    @State private var shareItem: MailURLItem?
    @State private var exportURL: URL?
    @State private var attachmentError: String?

    private var senderKey: String { ThreadPeople.email(row).lowercased() }

    private var html: String? {
        guard let value = content?.text_html, !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        return value
    }

    private var plain: String? {
        guard let value = content?.text_plain, !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        return value
    }

    private var allowsImages: Bool {
        switch store.remoteImagePolicy {
        case .always: return true
        case .never: return imagesOnce
        case .ask: return imagesOnce || store.trustedImageSenders.contains(senderKey)
        }
    }

    private var canvasMode: EmailCanvasMode {
        guard html != nil else { return .themed }
        if let saved = store.senderCanvasOverrides[senderKey] { return saved }
        switch store.htmlDefault {
        case .lightPage: return .lightPage
        case .original: return .original
        case .auto:
            let complex = analysis?.isComplexHTML ?? (plain == nil)
            if complex { return theme.isDark ? .lightPage : .original }
            return .themed
        }
    }

    private var attachments: [MxrAttachmentMeta] {
        content?.attachments.filter { !$0.is_inline } ?? []
    }

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            header
            if html != nil {
                shieldChip
                MXSegmentedControl(
                    selection: Binding(
                        get: { canvasMode },
                        set: { store.setSenderCanvasOverride($0, for: senderKey) }
                    ),
                    segments: EmailCanvasMode.allCases.map { MXSegment($0, title: $0.label) }
                )
            }
            messageBody
            if !attachments.isEmpty {
                attachmentList
            }
        }
        .task(id: row.id) {
            guard analysis == nil, let html else { return }
            let result = await Task.detached(priority: .userInitiated) {
                EmailHTMLAnalysis.analyze(rawHTML: html, allowRemoteImages: false, showQuotedText: false)
            }.value
            analysis = result
        }
        .sheet(isPresented: $showsShield) {
            shieldSheet
        }
        .quickLookPreview($previewURL)
        .sheet(item: $shareItem) { item in
            MailShareSheet(items: [item.url])
                .presentationDetents([.medium, .large])
        }
        .fileMover(
            isPresented: Binding(get: { exportURL != nil }, set: { if !$0 { exportURL = nil } }),
            file: exportURL
        ) { result in
            switch result {
            case .success(let url):
                store.showToast(UndoToastState(message: "Saved \(url.lastPathComponent) to Files", glyphName: MXGlyph.folder.systemName, canUndo: false))
            case .failure(let error):
                if (error as? CocoaError)?.code != .userCancelled {
                    attachmentError = "Could not save the file. \(error.localizedDescription)"
                }
            }
        }
    }

    private var header: some View {
        HStack(alignment: .top, spacing: MXSpace.leadGap) {
            Button {
                onOpenSender?()
            } label: {
                MXAvatar(name: row.sender)
            }
            .buttonStyle(.plain)
            .disabled(onOpenSender == nil)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                Button {
                    onOpenSender?()
                } label: {
                    Text(row.sender)
                        .mxFont(.heading)
                        .foregroundStyle(theme.text1)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                }
                .buttonStyle(.plain)
                .disabled(onOpenSender == nil)
                .accessibilityHint(onOpenSender == nil ? "" : "Shows who this sender is and their mail")
                .accessibilityIdentifier("reader.sender")
                Text(metaLine)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
                    .onLongPressGesture {
                        showsLongDate.toggle()
                    }
                    .accessibilityAction(named: showsLongDate ? "Show the short date" : "Show the full date") {
                        showsLongDate.toggle()
                    }
            }
            Spacer(minLength: MXSpace.s)
            if let onFold {
                Button(action: onFold) {
                    MXIcon(.up, size: .meta)
                        .foregroundStyle(theme.text3)
                        .frame(width: MXHit.min, height: MXHit.min)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Fold this message")
            }
        }
    }

    private var metaLine: String {
        let time = showsLongDate ? MXDate.long(row.date) : MXDate.received(row.date)
        var names: [String] = []
        for person in row.to + row.cc {
            let name = person.email.lowercased() == myEmail ? "you" : person.displayName
            if !names.contains(name) { names.append(name) }
        }
        guard !names.isEmpty else { return time }
        return "to \(ThreadPeople.list(names)) · \(time)"
    }

    @ViewBuilder
    private var shieldChip: some View {
        if let analysis, !allowsImages, analysis.trackerCount > 0 || !analysis.blockedHosts.isEmpty {
            Button {
                showsShield = true
            } label: {
                HStack(spacing: MXSpace.xs) {
                    MXIcon(.trackersBlocked, size: .meta)
                    Text(shieldText(analysis))
                        .mxFont(.meta)
                }
                .foregroundStyle(theme.text2)
                .padding(.horizontal, MXSpace.s)
                .frame(minHeight: MXSize.chipHeight)
                .background(theme.inkFill, in: Capsule())
                .frame(minHeight: MXHit.min)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Shows what was blocked")
        }
    }

    private func shieldText(_ analysis: EmailHTMLAnalysis) -> String {
        if analysis.trackerCount > 0 {
            return "\(MailText.plural(analysis.trackerCount, "tracker")) blocked · images off"
        }
        return "Images off · \(MailText.plural(analysis.blockedHosts.count, "source")) blocked"
    }

    private var shieldSheet: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.m) {
                    Text("Loading images tells the sender you opened this message. These sources were blocked.")
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .fixedSize(horizontal: false, vertical: true)
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(analysis?.blockedHosts ?? [], id: \.self) { host in
                            HStack(spacing: MXSpace.s) {
                                MXIcon(.block, size: .meta)
                                    .foregroundStyle(theme.text3)
                                Text(host)
                                    .mxFont(.body)
                                    .foregroundStyle(theme.text1)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                            }
                            .frame(minHeight: MXHit.min)
                            MXHairline()
                        }
                    }
                    MXPrimaryButton("Load images once", fullWidth: true) {
                        imagesOnce = true
                        showsShield = false
                    }
                    if store.remoteImagePolicy == .ask {
                        MXSecondaryButton("Always load images from \(row.sender)", fullWidth: true) {
                            store.trustRemoteImages(for: senderKey)
                            showsShield = false
                        }
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.l)
            }
            .background(theme.inkOverlay.ignoresSafeArea())
            .mxInlineTitle("Blocked on this message")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { showsShield = false }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    @ViewBuilder
    private var messageBody: some View {
        if canvasMode == .themed, let plain {
            nativeBody(plain)
        } else if let html {
            canvas(html)
        } else if let plain {
            nativeBody(plain)
        } else {
            Text(row.snippet.isEmpty ? "This message has no text." : row.snippet)
                .mxFont(.reading)
                .foregroundStyle(row.snippet.isEmpty ? theme.text3 : theme.text1)
        }
    }

    private func nativeBody(_ text: String) -> some View {
        let parts = PlainBodyParts.split(text)
        let signed = ThreadSignature.split(parts.visible)
        return VStack(alignment: .leading, spacing: MXSpace.m) {
            if !signed.body.isEmpty {
                Text(MailText.linkified(signed.body, linkColor: theme.signal))
                    .mxFont(.reading)
                    .foregroundStyle(theme.text1)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let signature = signed.signature {
                if signed.lineCount <= 4 || showsSignature {
                    Text(MailText.linkified(signature, linkColor: theme.signal))
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                } else {
                    quietToggle("Show signature · \(MailText.plural(signed.lineCount, "line"))") {
                        showsSignature = true
                    }
                }
            }
            if let quoted = parts.quoted {
                if showsQuoted {
                    Text(MailText.linkified(quoted, linkColor: theme.signal))
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.leading, MXSpace.m)
                        .overlay(alignment: .leading) {
                            Rectangle()
                                .fill(theme.rule)
                                .frame(width: MXSize.landingLine)
                        }
                    quietToggle("Hide quoted text") { showsQuoted = false }
                } else {
                    quietToggle("Show quoted text · \(MailText.plural(parts.quotedLineCount, "line"))") {
                        showsQuoted = true
                    }
                }
            }
        }
    }

    private func canvas(_ html: String) -> some View {
        let bleeds = canvasMode != .themed
        return VStack(alignment: .leading, spacing: MXSpace.s) {
            EmailHTMLWebView(
                messageID: row.id,
                html: html,
                canvasMode: canvasMode,
                isDarkTheme: theme.isDark,
                themeDeskHex: MailColor.hex(theme.inkDesk),
                themeLampHex: MailColor.hex(theme.inkLamp),
                themeTextHex: MailColor.hex(theme.text1),
                themeSignalHex: MailColor.hex(theme.signal),
                allowRemoteImages: allowsImages,
                showQuotedText: showsQuoted,
                apiClient: store.isSampleMode ? nil : store.api,
                cacheStore: store.cache,
                contentHeight: $canvasHeight,
                onOpenURL: onOpenURL
            )
            .frame(height: max(canvasHeight, 120))
            .overlay(alignment: .top) { if bleeds { MXHairline(strong: true) } }
            .overlay(alignment: .bottom) { if bleeds { MXHairline(strong: true) } }
            .padding(.horizontal, bleeds ? -MXSpace.pageX : 0)
            if analysis?.hasQuotedText == true {
                quietToggle(showsQuoted ? "Hide quoted text" : "Show quoted text") {
                    showsQuoted.toggle()
                }
            }
        }
    }

    private func quietToggle(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .frame(minHeight: MXHit.min, alignment: .leading)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private var attachmentList: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(attachments) { file in
                Button {
                    Task {
                        if let url = await fetch(file) { previewURL = url }
                    }
                } label: {
                    HStack(spacing: MXSpace.m) {
                        MXIcon(file.mime_type.lowercased().hasPrefix("text/calendar") ? .calendar : .attachment, size: .row)
                            .foregroundStyle(theme.text2)
                        Text(file.filename.isEmpty ? "Attachment" : file.filename)
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Spacer(minLength: MXSpace.s)
                        if busyAttachmentID == file.id {
                            ProgressView()
                                .tint(theme.text3)
                        } else {
                            Text(MailText.bytes(file.size_bytes))
                                .mxFont(.meta)
                                .foregroundStyle(theme.text3)
                        }
                    }
                    .frame(minHeight: MXHit.min)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(busyAttachmentID != nil)
                .contextMenu {
                    Button {
                        Task {
                            if let url = await fetch(file) { shareItem = MailURLItem(url: url) }
                        }
                    } label: {
                        Label("Share", systemImage: MXGlyph.share.systemName)
                    }
                    Button {
                        Task {
                            if let url = await fetch(file) { exportURL = url }
                        }
                    } label: {
                        Label("Save to Files", systemImage: MXGlyph.folder.systemName)
                    }
                }
                .accessibilityHint("Opens a preview. Long press to share or save.")
            }
            if let attachmentError {
                Text(attachmentError)
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func fetch(_ file: MxrAttachmentMeta) async -> URL? {
        attachmentError = nil
        if store.isSampleMode {
            attachmentError = "Sample mail has no real files to open."
            return nil
        }
        busyAttachmentID = file.id
        defer { busyAttachmentID = nil }
        do {
            let (data, filename, _) = try await store.api.downloadAttachment(messageID: row.id, attachmentID: file.id)
            let folder = FileManager.default.temporaryDirectory
                .appendingPathComponent("mxr-attachments", isDirectory: true)
                .appendingPathComponent(UUID().uuidString, isDirectory: true)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let url = folder.appendingPathComponent(ThreadFiles.safeName(filename.isEmpty ? file.filename : filename))
            try data.write(to: url, options: .atomic)
            return url
        } catch {
            MXHaptics.shared.failure()
            attachmentError = "Could not open \(file.filename). \(error.localizedDescription)"
            return nil
        }
    }
}

private struct ThreadTodoTarget: Identifiable {
    let messageID: String
    let title: String
    var id: String { messageID }
}

private struct ThreadBlockTarget: Identifiable {
    let accountID: String
    let email: String
    let name: String
    var id: String { "\(accountID).\(email)" }
}

private struct ThreadMoveTarget: Identifiable {
    let threadID: String
    let messageID: String
    let senderLabel: String
    let subjectLabel: String
    let senderRule: Bool
    let fromMode: String
    var id: String { "\(messageID).\(senderRule)" }
}

private enum ThreadPeople {
    static func email(_ row: MxrMessageRow) -> String {
        if let detail = row.sender_detail, detail.contains("@") {
            return ComposeAddress.bare(detail)
        }
        return ComposeAddress.bare(row.sender)
    }

    static func firstName(_ name: String) -> String {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.contains("@"), !trimmed.contains(" ") {
            return String(trimmed.split(separator: "@").first ?? Substring(trimmed))
        }
        return String(trimmed.split(separator: " ").first ?? Substring(trimmed))
    }

    static func list(_ names: [String]) -> String {
        switch names.count {
        case 0: return ""
        case 1: return names[0]
        case 2...4: return names.dropLast().joined(separator: ", ") + " and " + (names.last ?? "")
        default: return names.prefix(2).joined(separator: ", ") + " and \(names.count - 2) others"
        }
    }
}

private enum ThreadSignature {
    static func split(_ text: String) -> (body: String, signature: String?, lineCount: Int) {
        let marker = String(repeating: "-", count: 2)
        let lines = text.components(separatedBy: "\n")
        guard let index = lines.lastIndex(where: { $0 == marker || $0 == marker + " " }), index > 0 else {
            return (text, nil, 0)
        }
        let tail = lines[(index + 1)...]
        let signature = tail.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        guard !signature.isEmpty else { return (text, nil, 0) }
        let body = lines[..<index].joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        let count = tail.filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }.count
        return (body, signature, count)
    }
}

private enum ThreadFiles {
    static func safeName(_ name: String) -> String {
        let cleaned = name
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: ":", with: "_")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return cleaned.isEmpty || cleaned == "." || cleaned == ".." ? "attachment" : cleaned
    }
}
