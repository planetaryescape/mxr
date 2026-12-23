import SwiftUI

public struct AskView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion

    private let initialQuestion: String?
    private let onNavigate: (AppRoute) -> Void

    @State private var availability: MxrAskAvailability?
    @State private var availabilityError: String?
    @State private var isLoadingAvailability = false
    @State private var conversation: MxrAskConversation?
    @State private var conversationError: String?
    @State private var isLoadingConversation = false
    @State private var draft = ""
    @State private var sendingText: String?
    @State private var decidingCallIDs: Set<String> = []
    @State private var isCancelling = false
    @State private var live = MxrAskLiveState()
    @State private var phraseSince = Date()
    @State private var isRefetching = false
    @State private var refetchAgain = false
    @State private var changedCounts: [String: Int] = [:]
    @State private var models: MxrAskModels?
    @State private var showsServicePicker = false
    @State private var permission: MxrPermissionRequired?
    @State private var isChangingService = false
    @State private var servicePermission: MxrPermissionRequired?
    @State private var didSendInitial = false
    @State private var showsHistory = false
    @State private var showsTrustInfo = false
    @FocusState private var inputFocused: Bool

    public init(initialQuestion: String?, onNavigate: @escaping (AppRoute) -> Void) {
        self.initialQuestion = initialQuestion
        self.onNavigate = onNavigate
    }

    private static let suggestions = [
        "Who is waiting on me?",
        "What needs me today?",
        "Find newsletters I never open and tidy them up"
    ]

    private var canSend: Bool {
        guard !store.isSampleMode, availability?.available == true, sendingText == nil else { return false }
        return !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var isRunning: Bool {
        sendingText != nil || conversation?.isRunning == true
    }

    private var hasWaitingCards: Bool {
        !(conversation?.activePending.isEmpty ?? true)
    }

    public var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    header
                    content
                    Color.clear.frame(height: 1).id("ask.bottom")
                }
                .padding(.bottom, MXSpace.xl)
            }
            .scrollDismissesKeyboard(.interactively)
            .onChange(of: scrollToken) { _, _ in
                withAnimation(reduceMotion ? nil : MXMotion.easeOut(duration: MXMotion.base)) {
                    proxy.scrollTo("ask.bottom", anchor: .bottom)
                }
            }
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .safeAreaInset(edge: .bottom, spacing: 0) { composer }
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .mxOfflineBanner(store.offlineBannerMessage)
        .environment(\.openURL, OpenURLAction { url in
            if let target = MxrAskText.linkTarget(url) {
                open(target)
                return .handled
            }
            return .systemAction
        })
        .refreshable { await refresh() }
        .task { await loadAvailability() }
        .task { await listen() }
        .task(id: followKey) { await follow() }
        .onChange(of: live.line) { _, _ in phraseSince = .now }
        .sheet(isPresented: $showsServicePicker) {
            if let models {
                AskServicePicker(
                    models: models,
                    permission: store.hasCapability(MxrRemoteCapability.admin) ? nil : store.permissionNeeded(MxrRemoteCapability.admin)
                ) { choice in
                    Task { await pickService(choice) }
                }
            }
        }
        .permissionSheet($servicePermission)
        .sheet(isPresented: $showsHistory) {
            AskHistorySheet(currentID: conversation?.id) { id in
                showsHistory = false
                Task { await openConversation(id: id) }
            } onDeleted: { id in
                if conversation?.id == id { startNew() }
            }
        }
        .permissionSheet($permission)
        .alert(trustTitle, isPresented: $showsTrustInfo) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(trustExplanation)
        }
    }

    private var scrollToken: String {
        let items = conversation?.items.count ?? 0
        let pending = conversation?.activePending.count ?? 0
        return "\(conversation?.id ?? "")-\(items)-\(pending)-\(conversation?.status ?? "")-\(sendingText ?? "")-\(live.writing?.count ?? 0)"
    }

    private var followKey: String {
        "\(conversation?.id ?? "")|\(conversation?.isRunning == true)|\(store.isSSEConnected)"
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: MXSpace.xxs) {
            Text("Ask")
                .mxFont(.largeTitle)
                .foregroundStyle(theme.text1)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            if let title = conversation?.title, !title.isEmpty {
                Text(title)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .lineLimit(2)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.s)
        .padding(.bottom, MXSpace.m)
    }

    @ViewBuilder
    private var content: some View {
        if store.isSampleMode {
            MXEmptyState(
                title: "Ask needs your server.",
                next: "Connect your mxr server to ask about your mail. Sample mail has nothing to ask about."
            )
        } else if availability == nil && availabilityError == nil {
            MXSkeletonList(isLoading: true, rowCount: 4, hasLead: false) { EmptyView() }
        } else if let availabilityError, availability == nil {
            MXErrorState(
                title: "Ask did not load.",
                stillWorks: "Search still finds your mail.",
                fixTitle: "Try again",
                onFix: { Task { await loadAvailability() } },
                details: availabilityError
            )
        } else if let availability, !availability.available {
            MXErrorState(
                title: "Ask is not set up yet.",
                stillWorks: unavailableText(availability),
                fixTitle: "Check again",
                onFix: { Task { await loadAvailability() } }
            )
        } else if isLoadingConversation && conversation == nil {
            MXSkeletonList(isLoading: true, rowCount: 4, hasLead: false) { EmptyView() }
        } else if let conversationError, conversation == nil {
            MXErrorState(
                title: "This conversation did not load.",
                fixTitle: "Start a new one",
                onFix: { startNew() },
                details: conversationError
            )
        } else if conversation == nil && sendingText == nil {
            emptyState
        } else {
            transcript
        }
    }

    private func unavailableText(_ availability: MxrAskAvailability) -> String {
        let reason = availability.reason?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let setup = "Set it up in Settings on the computer that runs mxr."
        return reason.isEmpty ? setup : "\(reason) \(setup)"
    }

    private var emptyState: some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text("Ask about your mail, or have mxr do the tedious part.")
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                Text("Answers point to the emails they come from. Changes wait for you to apply them.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(alignment: .leading, spacing: MXSpace.s) {
                ForEach(Array(Self.suggestions.enumerated()), id: \.offset) { index, suggestion in
                    Button {
                        Task { await send(suggestion) }
                    } label: {
                        HStack(spacing: MXSpace.s) {
                            MXIcon(.ask, size: .meta)
                                .foregroundStyle(theme.signal)
                                .accessibilityHidden(true)
                            Text(suggestion)
                                .mxFont(.control)
                                .foregroundStyle(theme.text1)
                                .multilineTextAlignment(.leading)
                        }
                        .padding(.horizontal, MXSpace.m)
                        .frame(minHeight: MXHit.min)
                        .background(
                            Capsule(style: .continuous).fill(theme.inkLamp)
                        )
                        .contentShape(Capsule(style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .disabled(availability?.available != true)
                    .accessibilityIdentifier("ask.suggestion.\(index)")
                }
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.l)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var transcript: some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            if let conversation {
                ForEach(AskTranscript.blocks(for: conversation)) { block in
                    blockView(block, in: conversation)
                }
            }
            if let sendingText {
                AskUserBubble(text: sendingText)
            }
            if isRunning, sendingText == nil, let writing = live.writing, !writing.isEmpty {
                AskLiveAnswer(text: writing)
            }
            if isRunning {
                liveLine
            } else if let conversation {
                ForEach(conversation.activePending) { pending in
                    if pending.isApproval {
                        AskApprovalCard(
                            pending: pending,
                            isDeciding: decidingCallIDs.contains(pending.call_id),
                            onApply: { Task { await decide(.approve(callID: pending.call_id)) } },
                            onSendBack: { note in Task { await decide(.reject(callID: pending.call_id, reason: note)) } }
                        )
                    } else if pending.isQuestion {
                        AskQuestionCard(
                            pending: pending,
                            isDeciding: decidingCallIDs.contains(pending.call_id),
                            onAnswer: { answers in Task { await decide(.answer(callID: pending.call_id, answers: answers)) } },
                            onSkip: { Task { await decide(.reject(callID: pending.call_id, reason: nil)) } }
                        )
                    }
                }
                if let notice = conversation.outcomeNotice {
                    outcomeView(notice)
                }
            }
        }
        .padding(.top, MXSpace.s)
    }

    @ViewBuilder
    private func blockView(_ block: AskTranscriptBlock, in conversation: MxrAskConversation) -> some View {
        switch block.kind {
        case .user(let text):
            AskUserBubble(text: text)
        case .answer(let item):
            AskAnswerView(
                item: item,
                failedTitles: item.failed_call_ids.map { conversation.stepTitle(forCallID: $0) ?? MxrAskText.toolWords($0) },
                onOpen: open
            )
        case .summary(let item):
            AskSummaryRow(text: item.text)
        case .steps(let items):
            AskStepsView(conversationID: conversation.id, items: items, onOpen: open)
        }
    }

    private var liveLine: some View {
        HStack(spacing: MXSpace.s) {
            ProgressView()
                .tint(theme.text3)
            Text(liveLineText)
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
                .lineLimit(2)
                .accessibilityAddTraits(.updatesFrequently)
            Spacer(minLength: MXSpace.s)
            AskElapsed(startedAt: live.startedAt, phraseSince: phraseSince, serviceName: serviceName)
            if conversation?.isRunning == true {
                Button {
                    Task { await stop() }
                } label: {
                    Text(isCancelling ? "Stopping" : "Stop")
                        .mxFont(.control)
                }
                .buttonStyle(MXQuietButtonStyle(tone: .danger))
                .disabled(isCancelling)
                .accessibilityIdentifier("ask.stop")
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .frame(minHeight: MXHit.min)
    }

    private var serviceName: String? {
        models?.currentChoice?.label ?? availability?.model
    }

    private var liveLineText: String {
        guard let conversation, sendingText == nil else { return "Reading your request" }
        if live.progress != nil || live.writing != nil { return live.line }
        let lastUser = conversation.items.lastIndex { $0.kind == "user" } ?? -1
        let afterUser = conversation.items.suffix(from: max(lastUser + 1, 0))
        if let running = afterUser.last(where: { $0.isToolCall && $0.state == "running" }) {
            return running.stepTitle
        }
        if afterUser.contains(where: \.isToolCall) { return "Deciding what to do next" }
        return "Reading your request"
    }

    private func outcomeView(_ notice: MxrAskOutcomeNotice) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                MXIcon(notice.kind == .failed ? .warning : .seen, size: .meta)
                    .foregroundStyle(notice.kind == .failed ? theme.danger : theme.text3)
                    .accessibilityHidden(true)
                Text(notice.message)
                    .mxFont(.body)
                    .foregroundStyle(notice.kind == .failed ? theme.danger : theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if notice.kind == .stepLimit {
                MXSecondaryButton("Keep going") {
                    Task { await send("Go on.") }
                }
                .accessibilityIdentifier("ask.keepGoing")
            }
            if let detail = notice.detail, !detail.isEmpty {
                AskDisclosure(title: "Details") {
                    Text(detail)
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text3)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .padding(.horizontal, MXSpace.pageX)
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            if hasWaitingCards && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text("Sending this declines what is waiting above.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.cue)
            }
            if !store.isSampleMode, availability?.available == true {
                AskServiceButton(
                    availability: availability,
                    models: models,
                    isChanging: isChangingService,
                    onTap: { showsServicePicker = true }
                )
            }
            HStack(alignment: .bottom, spacing: MXSpace.s) {
                TextField(composerPlaceholder, text: $draft, axis: .vertical)
                    .lineLimit(1...5)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .focused($inputFocused)
                    .submitLabel(.send)
                    .onSubmit { Task { await send(draft) } }
                    .padding(.horizontal, MXSpace.m)
                    .padding(.vertical, MXSpace.s)
                    .frame(minHeight: MXHit.min)
                    .background(
                        RoundedRectangle(cornerRadius: 22, style: .continuous).fill(theme.inkFill)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 22, style: .continuous)
                            .strokeBorder(theme.inputBorder, lineWidth: 1)
                    )
                    .disabled(store.isSampleMode || availability?.available != true)
                    .accessibilityLabel("Ask about your mail")
                    .accessibilityIdentifier("ask.input")
                Button {
                    Task { await send(draft) }
                } label: {
                    MXIcon(.send, size: .toolbar)
                        .foregroundStyle(canSend ? theme.onSignal : theme.text3)
                        .frame(width: MXHit.min, height: MXHit.min)
                        .background(Circle().fill(canSend ? theme.signal : theme.inkFill))
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .disabled(!canSend)
                .accessibilityLabel("Send")
                .accessibilityIdentifier("ask.send")
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.s)
        .padding(.bottom, MXSpace.s)
        .background(theme.inkDesk.opacity(0.96).ignoresSafeArea(edges: .bottom))
        .overlay(alignment: .top) { MXHairline() }
    }

    private var composerPlaceholder: String {
        if store.isSampleMode || availability?.available == false {
            return "Ask is not set up"
        }
        return "Ask about your mail, or say what to do"
    }

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                Button {
                    startNew()
                } label: {
                    Label("New conversation", systemImage: MXGlyph.compose.systemName)
                }
                .disabled(conversation == nil && sendingText == nil)
                Button {
                    showsHistory = true
                } label: {
                    Label("Past conversations", systemImage: MXGlyph.archive.systemName)
                }
                .disabled(store.isSampleMode)
                if let conversation {
                    Divider()
                    Button {
                        Task { await setTrust(!conversation.auto_approve) }
                    } label: {
                        if conversation.auto_approve {
                            Label("Ask before every change", systemImage: MXGlyph.block.systemName)
                        } else {
                            Label("Let reversible changes run without asking", systemImage: MXGlyph.check.systemName)
                        }
                    }
                    Button {
                        showsTrustInfo = true
                    } label: {
                        Label(conversation.auto_approve ? "Changes run without asking" : "Every change asks first", systemImage: MXGlyph.seen.systemName)
                    }
                }
            } label: {
                MXIcon(.more, size: .toolbar)
                    .foregroundStyle(theme.text2)
                    .frame(minWidth: MXHit.min, minHeight: MXHit.min)
            }
            .accessibilityLabel("More")
            .accessibilityIdentifier("ask.menu")
        }
    }

    private var trustTitle: String {
        conversation?.auto_approve == true ? "Changes run without asking" : "Every change asks first"
    }

    private var trustExplanation: String {
        if conversation?.auto_approve == true {
            return "Archive, read, star and moves run without asking in this conversation, and say so. Sending, deleting, trash, spam and rules still ask."
        }
        return "Every change waits for you to apply it in this conversation."
    }

    private func open(_ target: MxrAskLinkTarget) {
        inputFocused = false
        switch target {
        case .thread(let id):
            onNavigate(.thread(threadID: id))
        case .person(let id):
            onNavigate(.person(personKey: id, accountID: nil))
        }
    }

    private func loadAvailability() async {
        guard !store.isSampleMode else { return }
        isLoadingAvailability = true
        defer { isLoadingAvailability = false }
        do {
            availability = try await store.api.fetchAskAvailability()
            availabilityError = nil
            if availability?.available == true {
                models = try? await store.api.fetchAskModels()
            }
            if availability?.available == true, !didSendInitial,
               let question = initialQuestion?.trimmingCharacters(in: .whitespacesAndNewlines), !question.isEmpty {
                didSendInitial = true
                await send(question)
            }
        } catch {
            if availability == nil { availabilityError = error.localizedDescription }
        }
    }

    private func refresh() async {
        await loadAvailability()
        guard let id = conversation?.id else { return }
        if let fresh = try? await store.api.fetchAskConversation(id: id), conversation?.id == id {
            await apply(fresh)
        }
    }

    private func startNew() {
        live = MxrAskLiveState()
        conversation = nil
        conversationError = nil
        draft = ""
    }

    private func openConversation(id: String) async {
        live = MxrAskLiveState()
        isLoadingConversation = true
        conversationError = nil
        defer { isLoadingConversation = false }
        do {
            let loaded = try await store.api.fetchAskConversation(id: id)
            conversation = loaded
            changedCounts[loaded.id] = Self.changedCount(loaded)
        } catch {
            conversation = nil
            conversationError = error.localizedDescription
        }
    }

    private func send(_ raw: String) async {
        let message = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !message.isEmpty, !store.isSampleMode, availability?.available == true, sendingText == nil else { return }
        let typed = draft
        draft = ""
        sendingText = message
        MXHaptics.shared.screeningChoice()
        do {
            let updated = try await store.api.sendAsk(message: message, conversationID: conversation?.id)
            if conversation?.id != updated.id { live = MxrAskLiveState() }
            conversationError = nil
            sendingText = nil
            await apply(updated)
        } catch {
            sendingText = nil
            if draft.isEmpty { draft = typed.isEmpty ? message : typed }
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Could not send. \(error.localizedDescription)",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }

    private func decide(_ decision: MxrAskDecision) async {
        guard let id = conversation?.id else { return }
        let callID: String
        switch decision {
        case .approve(let value), .reject(let value, _), .answer(let value, _):
            callID = value
        }
        guard !decidingCallIDs.contains(callID) else { return }
        decidingCallIDs.insert(callID)
        defer { decidingCallIDs.remove(callID) }
        do {
            let updated = try await store.api.decideAsk(conversationID: id, decisions: [decision])
            if case .approve = decision { MXHaptics.shared.screeningChoice() }
            await apply(updated)
        } catch {
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Could not do that. \(error.localizedDescription)",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
            if let fresh = try? await store.api.fetchAskConversation(id: id), conversation?.id == id { await apply(fresh) }
        }
    }

    private func stop() async {
        guard let id = conversation?.id else { return }
        isCancelling = true
        defer { isCancelling = false }
        do {
            let stopped = try await store.api.cancelAsk(conversationID: id)
            if conversation?.id == id { await apply(stopped) }
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Could not stop. \(error.localizedDescription)",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }

    private func setTrust(_ enabled: Bool) async {
        guard let id = conversation?.id else { return }
        do {
            conversation = try await store.api.setAskAutoApprove(conversationID: id, enabled: enabled)
            store.showToast(UndoToastState(
                message: enabled ? "Reversible changes now run without asking here." : "Every change asks first here.",
                glyphName: MXGlyph.check.systemName,
                canUndo: false
            ))
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Could not change that. \(error.localizedDescription)",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }

    private func listen() async {
        for await event in store.askEvents() {
            guard let current = conversation, event.conversation_id == current.id else { continue }
            if event.isRunning {
                live = live.applying(event)
            }
            if MxrAskLiveState.needsRefetch(event) {
                Task { await refetch(current.id) }
            }
        }
    }

    private func follow() async {
        guard let id = conversation?.id, conversation?.isRunning == true else { return }
        let streaming = store.isSSEConnected
        if streaming { await refetch(id) }
        var failures = 0
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(streaming ? 10 : 2))
            guard !Task.isCancelled else { return }
            do {
                let fresh = try await store.api.fetchAskConversation(id: id)
                guard !Task.isCancelled, conversation?.id == id else { return }
                failures = 0
                await apply(fresh)
                if !fresh.isRunning { return }
            } catch {
                failures += 1
                if failures >= 5 {
                    store.showToast(UndoToastState(
                        message: "Lost touch with the server. Pull down to check again.",
                        glyphName: MXGlyph.offline.systemName,
                        canUndo: false
                    ))
                    return
                }
            }
        }
    }

    private func refetch(_ id: String) async {
        if isRefetching {
            refetchAgain = true
            return
        }
        isRefetching = true
        defer { isRefetching = false }
        repeat {
            refetchAgain = false
            guard let fresh = try? await store.api.fetchAskConversation(id: id), conversation?.id == id else { return }
            await apply(fresh)
        } while refetchAgain
    }

    private func apply(_ fresh: MxrAskConversation) async {
        let previous = changedCounts[fresh.id] ?? (conversation?.id == fresh.id ? Self.changedCount(conversation) : 0)
        conversation = fresh
        if !fresh.isRunning {
            live = MxrAskLiveState()
        }
        let now = Self.changedCount(fresh)
        changedCounts[fresh.id] = now
        if now != previous {
            await store.refreshSecondaryModes()
        }
    }

    static func changedCount(_ conversation: MxrAskConversation?) -> Int {
        conversation?.items.filter { $0.undoMutationID != nil }.count ?? 0
    }

    private func pickService(_ choice: MxrAskModelChoice) async {
        showsServicePicker = false
        isChangingService = true
        defer { isChangingService = false }
        do {
            models = try await store.api.setAskModel(choice.id)
            if let fresh = try? await store.api.fetchAskAvailability() { availability = fresh }
            store.showToast(UndoToastState(
                message: "\(choice.label) answers from the next message.",
                glyphName: MXGlyph.check.systemName,
                canUndo: false
            ))
        } catch {
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                servicePermission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Could not change who answers. \(error.localizedDescription)",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }
}
