import SwiftUI

public struct MailboxListView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let lensKind: String
    private let title: String
    private let labelID: String?
    private let labelColor: String?
    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: () -> Void
    private let showsAccountMenu: Bool

    @State private var isLoading = false
    @State private var isLoadingMore = false
    @State private var loadError: String?
    @State private var readOverrides: [String: Bool] = [:]
    @State private var starOverrides: [String: Bool] = [:]
    @State private var isEditing = false
    @State private var selection: Set<String> = []
    @State private var pendingBatch: MailBatch?
    @State private var isApplyingBatch = false
    @State private var snoozeTarget: MailThreadRowModel?
    @State private var discardTarget: MxrDraftSummary?
    @State private var replyQueue: [MxrReplyQueueMessage]?
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var rowFrames: [String: CGRect] = [:]
    @State private var rangeSelection: MXRangeSelection?

    public init(
        lensKind: String,
        title: String,
        labelID: String? = nil,
        labelColor: String? = nil,
        onNavigate: @escaping (AppRoute) -> Void,
        onManageAccounts: @escaping () -> Void = {},
        showsAccountMenu: Bool = true
    ) {
        self.lensKind = lensKind
        self.title = title
        self.labelID = labelID
        self.labelColor = labelColor
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
        self.showsAccountMenu = showsAccountMenu
    }

    private var cacheKey: String { store.mailboxKey(lensKind: lensKind, labelID: labelID) }

    private var response: MxrMailboxResponse? { store.mailboxCache[cacheKey] }

    private var threadRows: [MxrMessageRow] {
        var seen = Set<String>()
        return (response?.mailbox.groups.flatMap(\.rows) ?? []).filter { seen.insert($0.thread_id).inserted }
    }

    private var feed: MailboxFeed { MailboxFeed(lensKind: lensKind) }

    private var scopedReplyQueue: [MxrReplyQueueMessage] {
        let items = replyQueue ?? []
        guard let scope = store.selectedAccountID else { return items }
        return items.filter { $0.account_id == nil || $0.account_id == scope }
    }

    private var models: [MailThreadRowModel] {
        switch lensKind {
        case "reply_later":
            return scopedReplyQueue.map { message in
                MailThreadRowModel(
                    id: message.id,
                    threadID: message.thread_id,
                    accountID: message.account_id ?? "",
                    primary: message.senderName,
                    secondary: message.subject.isEmpty ? "No subject" : message.subject,
                    date: message.date ?? Date(),
                    messageIDs: [message.id],
                    avatarName: message.senderName,
                    trailText: message.date.map { MXDate.compact($0) }
                )
            }
        case "drafts":
            return store.drafts.map { draft in
                let recipients = draft.recipients.isEmpty ? "No recipients" : draft.recipients.prefix(3).joined(separator: ", ")
                return MailThreadRowModel(
                    id: draft.id,
                    threadID: nil,
                    accountID: draft.account_id,
                    primary: recipients,
                    secondary: draft.subject.isEmpty ? "No subject" : draft.subject,
                    date: draft.updated_at,
                    hasAttachments: draft.attachment_count > 0,
                    avatarName: draft.recipients.first ?? "?",
                    trailText: draft.conflict ? "Changed elsewhere" : (draft.send_at.map { "Sends \(MXDate.compact($0))" } ?? MXDate.compact(draft.updated_at)),
                    trailTone: draft.conflict ? .cue : .faint
                )
            }
        case "snoozed":
            return store.snoozed.map { item in
                MailThreadRowModel(
                    id: item.message_id,
                    threadID: item.thread_id,
                    accountID: item.account_id ?? "",
                    primary: item.sender ?? "Unknown sender",
                    secondary: item.subject ?? "No subject",
                    date: item.wake_at,
                    messageIDs: [item.message_id],
                    avatarName: item.sender ?? "?",
                    trailText: MXDate.received(item.wake_at)
                )
            }
        default:
            return threadRows.map { row in
                MailThreadRowModel(
                    row: row,
                    lensKind: lensKind,
                    showSnippet: store.showInboxSnippet,
                    readOverride: readOverrides[row.thread_id],
                    starOverride: starOverrides[row.thread_id]
                )
            }
        }
    }

    private var conversationCount: Int {
        switch lensKind {
        case "drafts": return store.drafts.count
        case "snoozed": return store.snoozed.count
        case "reply_later": return scopedReplyQueue.count
        default:
            if let total = response?.mailbox.counts.total, total > 0 { return Int(total) }
            return threadRows.count
        }
    }

    private var headerDetail: String {
        switch lensKind {
        case "drafts": MailText.plural(conversationCount, "draft")
        case "reply_later": MailText.plural(conversationCount, "message")
        default: MailText.plural(conversationCount, "conversation")
        }
    }

    private var headerAccent: Color? {
        lensKind == "label" ? MailColor.label(labelColor, fallback: theme.signal) : nil
    }

    private var hasData: Bool {
        switch feed {
        case .drafts, .snoozed: return true
        case .replyLater: return replyQueue != nil
        case .mailbox: return response != nil
        }
    }

    public var body: some View {
        let rows = models
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if lensKind != "inbox" {
                    ModeRootHeader(title, detail: headerDetail, accent: headerAccent)
                }
                MXSkeletonList(isLoading: !hasData && isLoading, rowCount: 9, hasLead: true) {
                    if rows.isEmpty {
                        if let loadError, !hasData {
                            MXErrorState(
                                title: "\(title) did not load.",
                                stillWorks: "Search still finds mail stored on this phone.",
                                fixTitle: "Try again",
                                onFix: { Task { await reload() } },
                                details: loadError
                            )
                        } else {
                            MXEmptyState(title: emptyTitle, next: emptyNext)
                        }
                    } else {
                        ForEach(Array(rows.enumerated()), id: \.element.id) { offset, model in
                            MailThreadRowView(
                                model: model,
                                isLit: store.litRowID == model.id,
                                isEditing: isEditing,
                                isSelected: selection.contains(model.id),
                                leading: leadingEdge(model),
                                trailing: trailingEdge(model),
                                onTap: { tap(model, at: offset, in: rows) },
                                isInbox: lensKind == "inbox",
                                onStar: store.hasCapability("mail_triage") ? { setStar(model, starred: !model.starred) } : nil,
                                onSelect: store.hasCapability("mail_triage") ? { startSelection(model.id) } : nil
                            )
                            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.rowSpace)) } action: { frame in
                                rowFrames[model.id] = frame
                            }
                            MXHairline()
                                .padding(.leading, MXSpace.rowX + MXSpace.leadW + MXSpace.leadGap)
                        }
                        if response?.mailbox.has_more == true && !isDedicatedFeed {
                            Button {
                                Task { await loadMore() }
                            } label: {
                                HStack(spacing: MXSpace.s) {
                                    if isLoadingMore { ProgressView().tint(theme.text3) }
                                    Text(isLoadingMore ? "Loading" : "Load more")
                                        .mxFont(.control)
                                        .foregroundStyle(theme.signal)
                                }
                                .frame(maxWidth: .infinity, minHeight: MXHit.min)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.mxRow)
                            .disabled(isLoadingMore)
                            .padding(.vertical, MXSpace.s)
                        }
                    }
                }
            }
            .padding(.bottom, lensKind == "inbox" ? MXSpace.l : 140)
            .coordinateSpace(.named(Self.rowSpace))
            .gesture(
                MXTwoFingerSelectGesture(
                    isEnabled: canSelect,
                    onBegan: { beginRangeSelection(at: $0.y, in: rows) },
                    onChanged: { extendRangeSelection(to: $0.y, in: rows) },
                    onEnded: { rangeSelection = nil }
                )
            )
        }
        .scrollDisabled(rangeSelection != nil)
        .environment(swipeCoordinator)
        .mxReturnedRow()
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationTitle(lensKind == "inbox" ? title : "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { navigationToolbar }
        .toolbar { batchToolbar }
        .onChange(of: isEditing, initial: true) { _, editing in
            store.isSelectingRows = editing
        }
        .onDisappear { store.isSelectingRows = false }
        .mxOfflineBanner(store.offlineBannerMessage)
        .refreshable { await refreshMail() }
        .task(id: cacheKey) {
            if lensKind == "inbox", let returned = store.litRowID, threadRows.contains(where: { $0.thread_id == returned }) { return }
            await reload()
        }
        .onChange(of: store.selectedAccountID) { _, _ in
            store.litRowID = nil
            selection.removeAll()
            isEditing = false
            readOverrides.removeAll()
            starOverrides.removeAll()
            Task { await reload() }
        }
        .sheet(item: $pendingBatch) { batch in
            MXProofSheet(
                title: batch.title,
                explanation: batch.explanation,
                items: batch.items,
                applyTitle: batch.applyTitle,
                isApplying: isApplyingBatch,
                onApply: { Task { await apply(batch) } },
                onCancel: { pendingBatch = nil }
            )
        }
        .sheet(item: $snoozeTarget) { target in
            SnoozeScheduleSheet(title: "When should this come back?", actionLabel: "Snooze") { date, label in
                snooze(target, until: date, label: label)
            }
        }
        .confirmationDialog(
            "Discard this draft?",
            isPresented: Binding(get: { discardTarget != nil }, set: { if !$0 { discardTarget = nil } }),
            titleVisibility: .visible,
            presenting: discardTarget
        ) { draft in
            Button("Discard draft", role: .destructive) {
                Task { await discard(draft) }
            }
            Button("Keep it", role: .cancel) { discardTarget = nil }
        } message: { draft in
            Text(draft.subject.isEmpty ? "This draft has no subject. It cannot be brought back." : "\"\(draft.subject)\" cannot be brought back.")
        }
    }

    private var isDedicatedFeed: Bool { feed != .mailbox }

    nonisolated private static let rowSpace = "mailbox.rows"

    private var canSelect: Bool { !isDedicatedFeed && store.hasCapability("mail_triage") && !models.isEmpty }

    private func beginRangeSelection(at y: CGFloat, in rows: [MailThreadRowModel]) {
        let ids = rows.map(\.id)
        guard canSelect, let index = MXRangeSelection.index(at: y, ids: ids, frames: rowFrames) else { return }
        swipeCoordinator.settleAll()
        if !isEditing {
            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) { isEditing = true }
        }
        let range = MXRangeSelection(anchor: index, base: selection)
        rangeSelection = range
        selection = range.selection(to: index, ids: ids)
        MXHaptics.shared.rowSelected()
    }

    private func extendRangeSelection(to y: CGFloat, in rows: [MailThreadRowModel]) {
        let ids = rows.map(\.id)
        guard let rangeSelection, let index = MXRangeSelection.index(at: y, ids: ids, frames: rowFrames) else { return }
        let next = rangeSelection.selection(to: index, ids: ids)
        if next != selection {
            selection = next
            MXHaptics.shared.rowSelected()
        }
    }

    @ToolbarContentBuilder
    private var navigationToolbar: some ToolbarContent {
        if lensKind == "inbox" {
            ToolbarItem(placement: .principal) {
                Button {
                    store.showSyncSheet = true
                } label: {
                    VStack(spacing: 0) {
                        Text(title)
                            .mxFont(.heading)
                            .foregroundStyle(theme.text1)
                        if let subtitle = inboxSubtitle {
                            Text(subtitle)
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                        }
                    }
                    .lineLimit(1)
                    .dynamicTypeSize(...DynamicTypeSize.xLarge)
                }
                .buttonStyle(.plain)
                .accessibilityHint("Show sync status")
            }
        }
        if showsAccountMenu && !isEditing {
            ToolbarItem(placement: .topBarLeading) {
                AccountMenuButton(onManageAccounts: onManageAccounts)
            }
        }
        ToolbarItem(placement: .topBarTrailing) {
            if isEditing {
                Button("Done") {
                    withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                        isEditing = false
                        selection = []
                    }
                }
                .foregroundStyle(theme.signal)
            } else {
                Menu {
                    if canSelect {
                        Button {
                            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) { isEditing = true }
                        } label: {
                            Label("Select", systemImage: MXGlyph.checkboxChecked.systemName)
                        }
                    }
                    if lensKind == "inbox" {
                        if !store.newSenders.isEmpty {
                            Button("Screen new senders") { onNavigate(.screener) }
                        }
                        if showsAccountMenu {
                            Button("Inbox and Boxes") { onNavigate(.inboxLayout) }
                        }
                    }
                    Button {
                        Task { await refreshMail() }
                    } label: {
                        Label("Refresh", systemImage: MXGlyph.retry.systemName)
                    }
                    Button {
                        store.showSyncSheet = true
                    } label: {
                        Label("Sync status", systemImage: MXGlyph.seen.systemName)
                    }
                } label: {
                    MXIcon(.more, size: .toolbar)
                        .foregroundStyle(theme.text2)
                        .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                }
                .accessibilityLabel("More")
            }
        }
    }

    @ToolbarContentBuilder
    private var batchToolbar: some ToolbarContent {
        if isEditing {
            ToolbarItemGroup(placement: .bottomBar) {
                Button {
                    stage(.doneHere)
                } label: {
                    Label("Done here", systemImage: MXGlyph.doneHere.systemName)
                }
                .disabled(selection.isEmpty || lensKind == "trash")
                Spacer()
                Button {
                    stage(.markRead)
                } label: {
                    Label("Mark read", systemImage: MXGlyph.read.systemName)
                }
                .disabled(selection.isEmpty)
                Spacer()
                Text(selection.isEmpty ? "Select conversations" : "\(selection.count) selected")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize()
                Spacer()
                Button(role: .destructive) {
                    stage(.trash)
                } label: {
                    Label("Trash", systemImage: MXGlyph.trash.systemName)
                }
                .disabled(selection.isEmpty || lensKind == "trash")
            }
        }
    }

    private var emptyTitle: String {
        switch lensKind {
        case "inbox": "Inbox is empty."
        case "starred": "Nothing is starred."
        case "sent": "Nothing sent yet."
        case "drafts": "No drafts."
        case "snoozed": "Nothing is snoozed."
        case "reply_later": "Nothing to reply to later."
        case "trash": "Trash is empty."
        case "spam": "No spam."
        case "all_mail": "No mail yet."
        default: "Nothing in \(title)."
        }
    }

    private var emptyNext: String? {
        switch lensKind {
        case "inbox": "New mail lands here as it arrives."
        case "snoozed": "Snoozed mail comes back to Inbox at its time."
        case "reply_later": "Mark a conversation Reply later from its menu."
        case "drafts": "Drafts you start on any device show here."
        case "saved_search": "A saved search runs again each time you open it."
        case "category": "Mail sorted into this category shows here."
        default: nil
        }
    }

    private func startSelection(_ id: String) {
        swipeCoordinator.settleAll()
        selection = [id]
        isEditing = true
        MXHaptics.shared.rowSelected()
    }

    private func tap(_ model: MailThreadRowModel, at index: Int, in rows: [MailThreadRowModel]) {
        if isEditing {
            if selection.contains(model.id) {
                selection.remove(model.id)
            } else {
                selection.insert(model.id)
            }
            MXHaptics.shared.rowSelected()
            return
        }
        store.litRowID = model.id
        if lensKind == "drafts" {
            store.activeCompose = ComposeTrigger(kind: "new", draftID: model.id)
            return
        }
        guard let threadID = model.threadID else { return }
        let ids = rows.compactMap(\.threadID)
        let position = ids.firstIndex(of: threadID) ?? index
        onNavigate(.thread(threadID: threadID, listThreadIDs: ids, index: position))
    }

    private func leadingEdge(_ model: MailThreadRowModel) -> MXSwipeEdge? {
        guard !isDedicatedFeed, lensKind != "trash" else { return nil }
        return configuredEdges(model).leading
    }

    private func configuredEdges(_ model: MailThreadRowModel) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        guard store.hasCapability("mail_triage") else { return (nil, nil) }
        let markRead = model.unread
        let readAction = MXSwipeAction(
            id: "read",
            title: markRead ? "Mark read" : "Mark unread",
            glyph: markRead ? .read : .unread,
            tone: markRead ? .signal : .neutral,
            removesRow: false
        ) {
            setRead(model, read: markRead)
        }
        let starAction = MXSwipeAction(
            id: "star",
            title: model.starred ? "Remove star" : "Star",
            glyph: model.starred ? .star : .starred,
            tone: .cue,
            removesRow: lensKind == "starred" && model.starred
        ) {
            setStar(model, starred: !model.starred)
        }
        let done = MXSwipeAction(id: "done", title: "Done here", glyph: .doneHere, tone: .signal) {
            doneHere(model)
        }
        let snooze = MXSwipeAction(id: "snooze", title: "Snooze", glyph: .snooze, tone: .cue, opensSheet: true) {
            snoozeTarget = model
        }
        return store.mailSwipes.edges([.read: readAction, .star: starAction, .done: done, .snooze: snooze])
    }

    private func trailingEdge(_ model: MailThreadRowModel) -> MXSwipeEdge? {
        switch lensKind {
        case "drafts":
            guard let draft = store.drafts.first(where: { $0.id == model.id }) else { return nil }
            return MXSwipeEdge(short: MXSwipeAction(id: "discard", title: "Discard", glyph: .trash, tone: .danger, opensSheet: true) {
                discardTarget = draft
            })
        case "snoozed":
            return MXSwipeEdge(short: MXSwipeAction(id: "wake", title: "Wake now", glyph: .inbox, tone: .signal) {
                wake(model)
            })
        case "reply_later":
            return MXSwipeEdge(short: MXSwipeAction(id: "replied", title: "Done", glyph: .doneHere, tone: .signal) {
                leaveReplyQueue(model)
            })
        case "trash":
            return nil
        default:
            return configuredEdges(model).trailing
        }
    }

    private func setRead(_ model: MailThreadRowModel, read: Bool) {
        guard let threadID = model.threadID, readOverrides[threadID] == nil else { return }
        readOverrides[threadID] = read
        Task {
            await store.toggleRead(messageIDs: model.messageIDs, read: read, threadID: threadID)
            readOverrides.removeValue(forKey: threadID)
        }
    }

    private var inboxSubtitle: String? {
        switch store.freshnessState {
        case .live:
            guard let unread = response?.mailbox.counts.unread, unread > 0 else { return nil }
            return "\(unread.formatted()) unread"
        case .pending(_, let changes):
            return "\(MailText.plural(changes, "change")) waiting"
        case .failing, .offline, .syncing:
            return store.freshnessState.text
        }
    }

    private func setStar(_ model: MailThreadRowModel, starred: Bool) {
        guard let threadID = model.threadID, starOverrides[threadID] == nil else { return }
        starOverrides[threadID] = starred
        Task {
            _ = await store.toggleStar(threadID: threadID, messageIDs: model.starTargets, starred: starred)
            starOverrides.removeValue(forKey: threadID)
        }
    }

    private func doneHere(_ model: MailThreadRowModel) {
        guard let threadID = model.threadID else { return }
        if store.litRowID == model.id { store.litRowID = nil }
        Task { await store.archiveMessages(model.messageIDs, threadID: threadID, label: model.secondary ?? model.primary) }
    }

    private func snooze(_ model: MailThreadRowModel, until date: Date, label: String) {
        guard let threadID = model.threadID, let messageID = model.latestMessageID else { return }
        Task { await store.snooze(messageID: messageID, threadID: threadID, until: MailText.iso(date), label: label) }
    }

    private func wake(_ model: MailThreadRowModel) {
        let removed = store.snoozed.filter { $0.message_id == model.id }
        store.snoozed.removeAll { $0.message_id == model.id }
        if store.isSampleMode {
            store.showToast(UndoToastState(message: "Back in Inbox: \(model.secondary ?? model.primary)", glyphName: MXGlyph.inbox.systemName, canUndo: false))
            return
        }
        Task {
            do {
                try await store.api.wakeSnoozed(messageID: model.id)
                store.showToast(UndoToastState(message: "Back in Inbox: \(model.secondary ?? model.primary)", glyphName: MXGlyph.inbox.systemName, canUndo: false))
                _ = await store.loadMailbox(lensKind: "inbox")
            } catch {
                store.snoozed.append(contentsOf: removed)
                MXHaptics.shared.failure()
                store.showToast(UndoToastState(message: "Could not wake this conversation. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
            }
        }
    }

    private func leaveReplyQueue(_ model: MailThreadRowModel) {
        guard let removed = replyQueue?.first(where: { $0.id == model.id }) else { return }
        replyQueue?.removeAll { $0.id == model.id }
        let subject = model.secondary ?? model.primary
        if store.isSampleMode {
            store.showToast(UndoToastState(message: "Out of Reply later: \(subject)", glyphName: MXGlyph.doneHere.systemName, canUndo: false))
            return
        }
        Task {
            do {
                try await store.api.setReplyLater(messageID: removed.id, flag: false)
                store.showToast(UndoToastState(message: "Out of Reply later: \(subject)", glyphName: MXGlyph.doneHere.systemName) {
                    do {
                        try await store.api.setReplyLater(messageID: removed.id, flag: true)
                        await reload()
                    } catch {
                        store.showToast(UndoToastState(message: "Could not put it back. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
                    }
                })
            } catch {
                replyQueue?.append(removed)
                MXHaptics.shared.failure()
                store.showToast(UndoToastState(message: "Could not update Reply later. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
            }
        }
    }

    private func discard(_ draft: MxrDraftSummary) async {
        discardTarget = nil
        guard let profile = DraftProfile(store: store) else { return }
        let before = store.drafts
        store.drafts.removeAll { $0.id == draft.id }
        if store.isSampleMode {
            store.showToast(UndoToastState(message: "Draft discarded", glyphName: MXGlyph.trash.systemName, canUndo: false))
            return
        }
        do {
            let session = try await profile.api.restoreComposeSession(draftID: draft.id)
            guard profile.store != nil else { return }
            await profile.api.discardComposeSession(draftPath: session.draftPath, expectedRevision: session.revision)
            guard profile.store != nil else { return }
            for local in await store.cache.listLocalDrafts(namespace: profile.namespace) where local.serverDraftPath == session.draftPath {
                await store.cache.deleteLocalDraft(id: local.id, namespace: profile.namespace)
            }
            guard profile.store != nil else { return }
            store.showToast(UndoToastState(message: "Draft discarded", glyphName: MXGlyph.trash.systemName, canUndo: false))
            if let fresh = try? await profile.api.fetchDrafts(), profile.store != nil { store.drafts = fresh }
        } catch {
            guard profile.store != nil else { return }
            store.drafts = before
            MXHaptics.shared.failure()
            store.showToast(UndoToastState(message: "Could not discard this draft. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
        }
    }

    private func stage(_ kind: MailBatch.Kind) {
        let chosen = models.filter { selection.contains($0.id) }
        guard !chosen.isEmpty else { return }
        let batch = MailBatch(kind: kind, rows: chosen)
        if chosen.count > 10 {
            pendingBatch = batch
        } else {
            Task { await apply(batch) }
        }
    }

    private func apply(_ batch: MailBatch) async {
        isApplyingBatch = true
        defer { isApplyingBatch = false }
        let messageIDs = batch.rows.flatMap(\.messageIDs)
        let threadIDs = Set(batch.rows.compactMap(\.threadID))
        let count = batch.rows.count
        let noun = MailText.plural(count, "conversation")
        func updateList() {
            switch batch.kind {
            case .markRead:
                for id in threadIDs { store.setThreadReadLocally(id, read: true) }
            case .doneHere, .trash:
                store.removeThreadsFromMailboxes(threadIDs)
            }
        }
        pendingBatch = nil
        withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
            isEditing = false
            selection = []
        }
        if store.isSampleMode {
            updateList()
            store.showToast(UndoToastState(message: "\(batch.pastTense): \(noun)", glyphName: batch.glyph.systemName) {
                store.enterSampleMode()
            })
            return
        }
        let workspace = store.credentials?.cacheNamespace
        do {
            let result: MxrMutationEnvelope
            switch batch.kind {
            case .doneHere: result = try await store.api.mutateArchive(messageIDs: messageIDs)
            case .markRead: result = try await store.api.mutateRead(messageIDs: messageIDs, read: true)
            case .trash: result = try await store.api.mutateTrash(messageIDs: messageIDs)
            }
            guard workspace == store.credentials?.cacheNamespace else { return }
            guard result.ok else {
                store.showToast(UndoToastState(message: "Some conversations didn’t change. Check the list and try again.", glyphName: MXGlyph.warning.systemName, canUndo: false))
                await reload()
                return
            }
            updateList()
            let mutationID = result.result?.mutation_id
            store.showToast(UndoToastState(message: "\(batch.pastTense): \(noun)", glyphName: batch.glyph.systemName, canUndo: mutationID != nil) {
                guard let mutationID, workspace == store.credentials?.cacheNamespace else { return }
                _ = try? await store.api.undoMutation(mutationID: mutationID)
                await store.refreshAll()
                await reload()
            })
            await store.refreshSecondaryModes()
        } catch {
            MXHaptics.shared.failure()
            store.showToast(UndoToastState(message: "Could not change \(noun). \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
            await reload()
        }
    }

    private func refreshMail() async {
        if lensKind == "inbox" {
            await store.triggerServerSync()
            if store.isSampleMode { return }
        }
        await reload()
    }

    private func reload() async {
        isLoading = true
        defer { isLoading = false }
        switch feed {
        case .replyLater:
            if store.isSampleMode {
                if replyQueue == nil { replyQueue = SampleMailboxProvider.replyQueue() }
                return
            }
            do {
                replyQueue = try await store.api.fetchReplyQueue()
                loadError = nil
            } catch {
                loadError = error.localizedDescription
            }
        case .drafts:
            guard !store.isSampleMode else { return }
            do {
                store.drafts = try await store.api.fetchDrafts()
                loadError = nil
            } catch {
                loadError = error.localizedDescription
            }
        case .snoozed:
            guard !store.isSampleMode else { return }
            do {
                store.snoozed = try await store.api.fetchSnoozed()
                loadError = nil
            } catch {
                loadError = error.localizedDescription
            }
        case .mailbox:
            let account = store.selectedAccountID
            let result = await store.loadMailbox(lensKind: lensKind, labelID: labelID)
            guard store.selectedAccountID == account else { return }
            if result == nil {
                loadError = "The server did not answer and nothing is stored on this phone yet."
            } else {
                loadError = nil
            }
        }
    }

    private func loadMore() async {
        guard feed == .mailbox, !isLoadingMore, !store.isSampleMode, let offset = response?.mailbox.next_offset else { return }
        let account = store.selectedAccountID
        let workspace = store.credentials?.cacheNamespace
        isLoadingMore = true
        defer { isLoadingMore = false }
        do {
            let page = try await store.api.fetchMailbox(
                lensKind: lensKind,
                labelID: labelID,
                accountID: account,
                limit: 50,
                offset: Int(offset)
            )
            guard account == store.selectedAccountID, workspace == store.credentials?.cacheNamespace,
                  let current = response, current.mailbox.next_offset == offset else { return }
            let merged = MxrMailboxResponse(
                sidebar: current.sidebar,
                mailbox: MxrMailboxPage(
                    lensLabel: current.mailbox.lensLabel,
                    view: current.mailbox.view,
                    counts: page.mailbox.counts,
                    has_more: page.mailbox.has_more,
                    next_offset: page.mailbox.next_offset,
                    groups: current.mailbox.groups + page.mailbox.groups
                )
            )
            store.mailboxCache[cacheKey] = merged
            if let creds = store.credentials {
                await store.cache.indexMessages(page.mailbox.groups.flatMap(\.rows), namespace: creds.cacheNamespace)
            }
        } catch {
            store.showToast(UndoToastState(message: "Could not load more. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
        }
    }
}

enum MailboxFeed: Equatable {
    case mailbox
    case drafts
    case snoozed
    case replyLater

    init(lensKind: String) {
        switch lensKind {
        case "drafts": self = .drafts
        case "snoozed": self = .snoozed
        case "reply_later": self = .replyLater
        default: self = .mailbox
        }
    }
}

struct MailBatch: Identifiable {
    enum Kind {
        case doneHere
        case markRead
        case trash
    }

    let id = UUID()
    let kind: Kind
    let rows: [MailThreadRowModel]

    var title: String {
        let noun = MailText.plural(rows.count, "conversation")
        switch kind {
        case .doneHere: return "Done here with \(noun)"
        case .markRead: return "Mark \(noun) read"
        case .trash: return "Move \(noun) to Trash"
        }
    }

    var explanation: String {
        switch kind {
        case .doneHere: return "These leave Inbox. They stay in All mail and search."
        case .markRead: return "These stay where they are, marked read."
        case .trash: return "These move to Trash. Undo brings them back."
        }
    }

    var applyTitle: String {
        switch kind {
        case .doneHere: return "Done here with \(rows.count)"
        case .markRead: return "Mark \(rows.count) read"
        case .trash: return "Trash \(rows.count)"
        }
    }

    var pastTense: String {
        switch kind {
        case .doneHere: return "Done here"
        case .markRead: return "Marked read"
        case .trash: return "Moved to Trash"
        }
    }

    var glyph: MXGlyph {
        switch kind {
        case .doneHere: return .doneHere
        case .markRead: return .read
        case .trash: return .trash
        }
    }

    var items: [MXProofItem] {
        rows.map { row in
            MXProofItem(
                id: row.id,
                primary: row.primary,
                secondary: row.secondary,
                trailing: row.trailText ?? MXDate.compact(row.date)
            )
        }
    }
}
