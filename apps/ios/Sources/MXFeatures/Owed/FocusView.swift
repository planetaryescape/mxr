import SwiftUI

@MainActor
@Observable
final class FocusModel {
    var session = FocusSession()
    var loadError: ModeLoadError?
    var partialError = false
    var gathering = true
    var more = 0
    var others = 0
    var nextPromise: MxrCommitment?
    var snippets: [String: String] = [:]
    var replying: String?
    private var replied: Set<String> = []

    func load(store: AppStore) async {
        gathering = true
        defer { gathering = false }
        if store.isSampleMode {
            let desk = SampleMailboxProvider.desk()
            apply(desk: desk, replyLater: SampleMailboxProvider.replyQueue(), scope: store.selectedAccountID)
            loadError = nil
            partialError = false
            return
        }
        var desk: MxrDeskData?
        var replyLater: [MxrReplyQueueMessage] = []
        var failure: Error?
        do {
            desk = try await store.api.fetchDesk(accountID: store.selectedAccountID, laneLimit: MxrAPIClient.deskFullLaneLimit)
        } catch {
            failure = error
        }
        do {
            replyLater = try await store.api.fetchReplyQueue()
        } catch {
            failure = failure ?? error
        }
        if desk == nil && replyLater.isEmpty, let failure {
            if session.total == 0 {
                loadError = ModeLoadError(failure, isOffline: store.isOffline)
            } else {
                partialError = true
            }
            return
        }
        loadError = nil
        partialError = failure != nil
        apply(desk: desk ?? MxrDeskData(), replyLater: replyLater, scope: store.selectedAccountID)
    }

    private func apply(desk: MxrDeskData, replyLater: [MxrReplyQueueMessage], scope: String?) {
        let items = FocusItem.build(owed: desk.owed.rows, replyLater: replyLater, accountScope: scope)
        let source = Set(items.map(\.threadID))
        for id in replied where !source.contains(id) {
            session.markHandled(id)
        }
        replied = replied.filter { source.contains($0) }
        session.sync(items)
        more = max(0, Int(desk.owed.total) - desk.owed.rows.count)
        others = Int(desk.people.others)
    }

    func noteReplied(_ threadID: String) {
        replied.insert(threadID)
    }

    func loadSnippet(for item: FocusItem, store: AppStore) async {
        guard snippets[item.threadID] == nil else { return }
        guard let thread = await store.loadThread(threadID: item.threadID) else {
            snippets[item.threadID] = ""
            return
        }
        let message = thread.messages.first { $0.id == item.messageID } ?? thread.messages.last
        let body = thread.bodies.first { $0.message_id == message?.id }?.text_plain
        let text = body.map { ModeText.firstLines($0, count: 12) } ?? message?.snippet
        snippets[item.threadID] = text ?? ""
    }

    func loadNextPromise(store: AppStore) async {
        let now = Date()
        var open: [MxrCommitment] = []
        if store.isSampleMode {
            open = SampleMailboxProvider.commitments(status: "open")
        } else {
            let ids = store.selectedAccountID.map { [$0] } ?? store.accounts.map(\.id)
            for id in ids {
                if let list = try? await store.api.fetchCommitments(accountID: id, status: "open") {
                    open += list
                }
            }
        }
        nextPromise = open
            .filter { $0.isYours && !$0.date_unverified && ($0.by_when ?? .distantPast) >= now }
            .min { ($0.by_when ?? .distantFuture) < ($1.by_when ?? .distantFuture) }
    }
}

public struct FocusView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    @Environment(\.dismiss) private var dismiss
    @State private var model = FocusModel()
    @State private var laterItem: FocusItem?

    private let onNavigate: (AppRoute) -> Void

    public init(onNavigate: @escaping (AppRoute) -> Void) {
        self.onNavigate = onNavigate
    }

    private var current: FocusItem? { model.session.current }

    public var body: some View {
        VStack(spacing: 0) {
            progressBar
            if let error = model.loadError, current == nil {
                ScrollView {
                    ModeLoadFailureView(place: "Focus", error: error) { Task { await model.load(store: store) } }
                }
            } else if !model.session.loaded {
                ScrollView {
                    MXSkeletonList(isLoading: true, rowCount: 4) { EmptyView() }
                }
            } else if let current {
                ScrollView {
                    card(current)
                        .id(current.threadID)
                        .transition(advanceTransition)
                }
                actionBar(current)
            } else {
                ScrollView { finish }
            }
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle(current == nil ? "Focus" : "\(model.session.position) of \(model.session.total)")
        .mxOfflineBanner(store.offlineBannerMessage)
        .task { await model.load(store: store) }
        .task(id: current?.threadID) {
            guard let current else { return }
            await model.loadSnippet(for: current, store: store)
        }
        .onChange(of: store.activeCompose == nil) { _, closed in
            guard closed, let threadID = model.replying else { return }
            model.replying = nil
            model.noteReplied(threadID)
            let model = model
            let store = store
            let wait = Double(max(store.undoSendSeconds, 0)) + 2
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(wait))
                await model.load(store: store)
            }
        }
        .sheet(item: $laterItem) { item in
            SnoozeScheduleSheet(title: "When should this come back?", actionLabel: "Not now") { date, label in
                Task { await putOff(item, until: date, label: label) }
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

    private var progressBar: some View {
        let total = model.session.total
        let fraction = total > 0 ? CGFloat(model.session.done) / CGFloat(total) : 0
        return GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Rectangle().fill(theme.rule)
                Rectangle()
                    .fill(theme.signal)
                    .frame(width: proxy.size.width * fraction)
                    .animation(reduceMotion ? nil : MXMotion.easeOut(duration: MXMotion.base), value: fraction)
            }
        }
        .frame(height: MXSize.progressLine)
        .accessibilityElement()
        .accessibilityLabel("Replies done")
        .accessibilityValue("\(model.session.done) of \(total)")
    }

    private func card(_ item: FocusItem) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            if model.partialError {
                HStack(spacing: MXSpace.s) {
                    Text("Some of who you owe could not be loaded.")
                        .mxFont(.meta)
                        .foregroundStyle(theme.danger)
                    Button("Try again") { Task { await model.load(store: store) } }
                        .buttonStyle(MXQuietButtonStyle(tone: .signal))
                }
            }
            HStack(spacing: MXSpace.m) {
                MXAvatar(name: item.sender, size: 48)
                VStack(alignment: .leading, spacing: 2) {
                    Text(item.sender)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                    Text(item.reason)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .lineLimit(2)
                }
            }
            Text(item.subject.isEmpty ? "(no subject)" : item.subject)
                .mxFont(.title)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            if let snippet = model.snippets[item.threadID] {
                if !snippet.isEmpty {
                    Text(snippet)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
            } else {
                ProgressView()
                    .tint(theme.text3)
            }
            Button {
                onNavigate(.thread(threadID: item.threadID))
            } label: {
                HStack(spacing: MXSpace.xs) {
                    Text("Open conversation")
                    MXIcon(.chevronRight, size: .meta)
                        .accessibilityHidden(true)
                }
            }
            .buttonStyle(MXQuietButtonStyle(tone: .signal))
            .padding(.leading, -MXSpace.s)
            .accessibilityIdentifier("focus.open")
        }
        .padding(MXSpace.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                .fill(theme.inkLamp)
        )
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.l)
    }

    private func actionBar(_ item: FocusItem) -> some View {
        let canSend = store.hasCapability("mail_send")
        let canTriage = store.hasCapability("mail_triage")
        return VStack(spacing: MXSpace.s) {
            if canSend {
                MXPrimaryButton("Reply to \(item.sender)", glyph: .reply, fullWidth: true) {
                    model.replying = item.threadID
                    OwedRowActions(store: store).reply(row(for: item))
                }
                .accessibilityIdentifier("focus.reply")
            }
            HStack(spacing: MXSpace.s) {
                MXSecondaryButton("Skip", fullWidth: true) {
                    withAnimation(reduceMotion ? .linear(duration: MXMotion.fast) : MXMotion.easeOut(duration: MXMotion.base)) {
                        model.session.skip()
                    }
                }
                .accessibilityIdentifier("focus.skip")
                if canTriage {
                    MXSecondaryButton("Done", fullWidth: true) {
                        Task { await markDone(item) }
                    }
                    .accessibilityIdentifier("focus.done")
                    MXSecondaryButton("Not now", fullWidth: true) {
                        laterItem = item
                    }
                    .accessibilityIdentifier("focus.later")
                }
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.s)
        .padding(.bottom, MXSpace.m)
        .background(theme.inkDesk)
    }

    private func row(for item: FocusItem) -> MxrDeskRow {
        MxrDeskRow(
            lane: "owed",
            account_id: item.accountID ?? "",
            thread_id: item.threadID,
            message_id: item.messageID,
            message_ids: [item.messageID],
            counterparty_email: item.sender,
            counterparty_name: item.sender,
            subject: item.subject,
            reason: item.reason,
            since: .now,
            age_seconds: 0
        )
    }

    private func advance(_ change: () -> Void) {
        withAnimation(reduceMotion ? .linear(duration: MXMotion.fast) : MXMotion.easeOut(duration: MXMotion.base)) {
            change()
        }
    }

    private func markDone(_ item: FocusItem) async {
        let model = model
        let threadID = item.threadID
        advance { model.session.markHandled(threadID) }
        let doneItem = MxrDeskDoneItem(thread_id: threadID, lane: item.source == .owed ? "owed" : nil)
        let ok = await OwedRowActions(store: store).done(
            items: [doneItem],
            label: item.subject.isEmpty ? item.sender : item.subject
        ) {
            model.session.restore(threadID)
        }
        if !ok { model.session.restore(threadID) }
    }

    private func putOff(_ item: FocusItem, until date: Date, label: String) async {
        let model = model
        let threadID = item.threadID
        advance { model.session.markHandled(threadID) }
        let ok = await OwedRowActions(store: store).later(
            threadIDs: [threadID],
            until: date,
            label: item.subject.isEmpty ? item.sender : item.subject,
            whenLabel: label
        ) {
            model.session.restore(threadID)
        }
        if !ok { model.session.restore(threadID) }
    }

    private var finishTitle: String {
        let session = model.session
        if model.more > 0 { return "That's this batch." }
        if !session.deferred.isEmpty { return "\(ModeCount.plural(session.deferred.count, "conversation")) skipped." }
        if session.total == 0 { return "Nobody you write with is waiting on a reply." }
        return "That's everyone you write with."
    }

    private var finishBody: String {
        var parts: [String] = []
        let done = model.session.done
        if done > 0 { parts.append("\(ModeCount.plural(done, "conversation")) handled.") }
        if model.more > 0 { parts.append("\(ModeCount.plural(model.more, "more conversation")) waiting on a reply.") }
        if model.others > 0 {
            parts.append("\(ModeCount.plural(model.others, "other")) who wrote to you \(model.others == 1 ? "is" : "are") in Messages.")
        }
        if let next = model.nextPromise, let due = next.by_when {
            let to = next.email.isEmpty ? "" : " to \(next.email)"
            parts.append("Next thing due: \(MXDate.compact(due)), \(next.what)\(to).")
        } else {
            parts.append("Nothing you promised is due.")
        }
        return parts.joined(separator: " ")
    }

    private var finish: some View {
        let session = model.session
        let cleared = model.more == 0 && session.deferred.isEmpty && session.total > 0
        return VStack(alignment: .leading, spacing: MXSpace.l) {
            MXEmptyState(
                title: finishTitle,
                next: finishBody,
                lowTidePlace: cleared ? "focus" : nil
            )
            VStack(spacing: MXSpace.s) {
                if model.more > 0 {
                    MXPrimaryButton("Continue with \(model.more) more", fullWidth: true) {
                        Task { await model.load(store: store) }
                    }
                }
                if !session.deferred.isEmpty {
                    MXSecondaryButton(session.deferred.count == 1 ? "Come back to it" : "Come back to them", fullWidth: true) {
                        advance { model.session.revisit() }
                    }
                    .accessibilityIdentifier("focus.revisit")
                }
                MXSecondaryButton("Back", fullWidth: true) { dismiss() }
                    .accessibilityIdentifier("focus.leave")
            }
            .padding(.horizontal, MXSpace.pageX)
        }
        .task { await model.loadNextPromise(store: store) }
    }
}
