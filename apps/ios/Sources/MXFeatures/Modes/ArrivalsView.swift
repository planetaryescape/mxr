import SwiftUI

public struct ArrivalsView: View {
    private enum Pane: String, Hashable {
        case since
        case sorting
        case taught

        init(raw: String) {
            switch raw.lowercased() {
            case "sorting", "needs_sorting", "not_sure", "needs-sorting": self = .sorting
            case "taught", "corrections", "what_you_taught": self = .taught
            default: self = .since
            }
        }
    }

    private static let defaultChoices: [MxrMoveChoice] = [
        MxrMoveChoice(mode: "messages", label: "Messages", key: "m"),
        MxrMoveChoice(mode: "todo", label: "To do", key: "t"),
        MxrMoveChoice(mode: "updates", label: "Updates", key: "u"),
        MxrMoveChoice(mode: "reading", label: "Reading", key: "r"),
        MxrMoveChoice(mode: "archive", label: "Archive", key: "a")
    ]

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var screen = ModeScreenState()
    @State private var tab: Pane
    @State private var list: MxrArrivalListData?
    @State private var listLimit = 200
    @State private var listFailed = false
    @State private var markedVisit = false
    @State private var expandedBuckets: Set<String> = []
    @State private var undoneCorrections: Set<Int64> = []
    @State private var undoingCorrection: Int64?

    private let onNavigate: (AppRoute) -> Void

    public init(initialTab: String = "since", onNavigate: @escaping (AppRoute) -> Void) {
        self.onNavigate = onNavigate
        self._tab = State(initialValue: Pane(raw: initialTab))
    }

    private var arrivals: MxrArrivalsData? { store.arrivalsData }

    private var needsSorting: [MxrNotSureItem] {
        (arrivals?.not_sure ?? []).filter { !screen.hiddenIDs.contains($0.message_id) }
    }

    private var corrections: [MxrCorrectionItem] {
        store.corrections.sorted { $0.created_at > $1.created_at }
    }

    public var body: some View {
        @Bindable var sheets = screen
        let actions = ModeActions(store: store)
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Arrivals", detail: arrivals.map { "since \($0.since_label)" })
                MXSegmentedControl(selection: $tab, segments: [
                    MXSegment(Pane.since, title: "Since last visit"),
                    MXSegment(Pane.sorting, title: store.needsSortingCount == 0 ? "Needs sorting" : "Needs sorting · \(store.needsSortingCount)"),
                    MXSegment(Pane.taught, title: "What you taught")
                ])
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.s)
                switch tab {
                case .since: sinceTab
                case .sorting: sortingTab(actions: actions)
                case .taught: taughtTab(actions: actions)
                }
            }
            .padding(.bottom, 120)
            .environment(swipeCoordinator)
        }
        .mxReturnedRow()
        .background(theme.inkDesk.ignoresSafeArea())
        .refreshable {
            await store.triggerServerSync()
            await loadList()
        }
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            await markArrivalsVisited()
        }
        .task(id: arrivals?.generated_at) {
            screen.hiddenIDs.removeAll()
            await loadList()
        }
        .sheet(item: $sheets.moveTarget) { target in
            MoveToModeSheet(
                messageID: target.messageID,
                senderLabel: target.senderLabel,
                subjectLabel: target.subjectLabel,
                initialSenderRule: target.senderRule
            ) { _ in
                screen.hide(target.messageID)
            }
        }
    }

    @ViewBuilder
    private var sinceTab: some View {
        if let arrivals {
            if arrivals.total == 0 {
                MXEmptyState(title: arrivals.clear_line ?? "Nothing new since \(arrivals.since_label).")
            } else {
                Text("\(arrivals.total) arrived since \(arrivals.since_label).")
                    .mxFont(.heading)
                    .foregroundStyle(theme.text1)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.l)
                    .accessibilityAddTraits(.isHeader)
                ForEach(arrivals.counts.filter { $0.count > 0 }) { count in
                    bucket(count)
                }
                if let list, Int(list.total) > list.items.count, listLimit < 1000 {
                    MXSecondaryButton("Show more arrivals (\(list.items.count) of \(list.total))", fullWidth: true) {
                        listLimit = min(listLimit + 200, 1000)
                        Task { await loadList() }
                    }
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.m)
                }
                if listFailed {
                    Text("Could not load the emails behind these counts. Pull to try again.")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.top, MXSpace.m)
                }
                if !arrivals.never_bury.isEmpty {
                    Text(arrivals.never_bury)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.top, MXSpace.l)
                }
            }
        } else {
            MXSkeletonList(isLoading: true, rowCount: 5) { EmptyView() }
        }
    }

    @ViewBuilder
    private func bucket(_ count: MxrArrivalCount) -> some View {
        let items = (list?.items ?? []).filter { $0.bucket == count.bucket }
        let expanded = expandedBuckets.contains(count.bucket)
        let shown = expanded ? items : Array(items.prefix(3))
        let canExpand = items.count > 3
        MXSectionHeader(
            count.label,
            count: Int(count.count),
            isFolded: canExpand ? !expanded : nil,
            onToggle: canExpand ? {
                withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                    if expanded {
                        expandedBuckets.remove(count.bucket)
                    } else {
                        expandedBuckets.insert(count.bucket)
                    }
                }
            } : nil
        )
        ForEach(shown) { item in
            arrivalRow(item, threadIDs: items.map(\.thread_id))
        }
    }

    private func arrivalRow(_ item: MxrArrivalItem, threadIDs: [String]) -> some View {
        let name = item.sender_name ?? item.sender_email
        return Button {
            store.litRowID = item.message_id
            onNavigate(.thread(
                threadID: item.thread_id,
                listThreadIDs: threadIDs,
                index: threadIDs.firstIndex(of: item.thread_id) ?? 0
            ))
        } label: {
            MXRow(
                primary: name,
                secondary: item.subject,
                isUnread: item.unread,
                isLit: store.litRowID == item.message_id,
                accessibilityLabel: ModeText.joined([name, item.unread ? "Unread" : nil, item.subject, item.reason])
            ) {
                MXAvatar(name: name)
            } trail: {
                if item.not_sure {
                    Text("Not sure")
                        .mxFont(.meta)
                        .foregroundStyle(theme.cue)
                }
                if store.isMixingAccounts {
                    MXAccountMark(tag: store.accountTag(for: item.account_id), slot: store.accountSlot(for: item.account_id))
                }
                MXRowTime(MXDate.compact(item.date))
            }
        }
        .buttonStyle(.mxRow)
    }

    @ViewBuilder
    private func sortingTab(actions: ModeActions) -> some View {
        let items = needsSorting
        if items.isEmpty {
            MXEmptyState(title: "Everything is where it belongs.")
        } else {
            if let line = arrivals?.not_sure_line, !line.isEmpty {
                Text(line)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.l)
            }
            MXSectionHeader("Needs sorting", count: max(items.count, store.needsSortingCount))
            ForEach(items) { item in
                sortingRow(item, actions: actions)
            }
            if store.needsSortingCount > items.count {
                Text("\(store.needsSortingCount - items.count) more older uncertain emails wait in Inbox.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.m)
            }
        }
    }

    private func sortingRow(_ item: MxrNotSureItem, actions: ModeActions) -> some View {
        let name = item.sender_name ?? item.sender_email
        let choices = item.choices.isEmpty ? Self.defaultChoices : item.choices
        let edges = sortingEdges(item, actions: actions)
        return MXSwipeRow(id: item.message_id, leading: edges.leading, trailing: edges.trailing) {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Button {
                    store.litRowID = item.message_id
                    onNavigate(.thread(threadID: item.thread_id))
                } label: {
                    MXRow(
                        primary: name,
                        secondary: item.subject,
                        isUnread: true,
                        isLit: store.litRowID == item.message_id,
                        accessibilityLabel: ModeText.joined([name, item.subject, item.line])
                    ) {
                        MXAvatar(name: name)
                    } trail: {
                        if store.isMixingAccounts {
                            MXAccountMark(tag: store.accountTag(for: item.account_id), slot: store.accountSlot(for: item.account_id))
                        }
                    }
                }
                .buttonStyle(.mxRow)
                if actions.canTriage {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: MXSpace.s) {
                            ForEach(choices) { choice in
                                modeChip(choice, item: item, actions: actions)
                            }
                        }
                        .padding(.leading, MXSpace.rowX + MXSpace.leadW + MXSpace.leadGap)
                        .padding(.trailing, MXSpace.rowX)
                    }
                    .padding(.bottom, MXSpace.s)
                }
            }
        }
    }

    private func modeChip(_ choice: MxrMoveChoice, item: MxrNotSureItem, actions: ModeActions) -> some View {
        let isGuess = choice.mode == item.mode
        return Button {
            move(item, to: choice.mode, actions: actions)
        } label: {
            HStack(spacing: MXSpace.xs) {
                MXIcon(ModeText.modeGlyph(choice.mode), size: .meta)
                    .accessibilityHidden(true)
                Text(choice.label)
                    .mxFont(.control)
                    .lineLimit(1)
            }
            .foregroundStyle(isGuess ? theme.text1 : theme.text2)
            .padding(.horizontal, MXSpace.m)
            .frame(minHeight: MXSize.chipHeight)
            .overlay(
                RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                    .strokeBorder(isGuess ? theme.signal : theme.rule, lineWidth: 1)
            )
            .frame(minHeight: MXHit.min)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(isGuess ? "\(choice.label), the guess" : choice.label)
    }

    private func sortingEdges(_ item: MxrNotSureItem, actions: ModeActions) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        guard actions.canTriage else { return (nil, nil) }
        let store = self.store
        let screen = self.screen
        let name = item.sender_name ?? item.sender_email
        let keep = MXSwipeAction(id: "keep", title: "Keep where it is", glyph: ModeText.modeGlyph(item.mode), tone: .signal) {
            screen.hide(item.message_id)
            Task {
                await store.moveMessage(messageID: item.message_id, toMode: item.mode, senderRule: false, label: name)
            }
        }
        let move = MXSwipeAction(id: "move", title: "Move", glyph: .move, tone: .neutral, opensSheet: true) {
            screen.moveTarget = ModeMoveTarget(
                messageID: item.message_id,
                senderLabel: name,
                subjectLabel: item.subject,
                senderRule: false
            )
        }
        return (MXSwipeEdge(short: keep), MXSwipeEdge(short: move))
    }

    private func move(_ item: MxrNotSureItem, to mode: String, actions: ModeActions) {
        let store = self.store
        let name = item.sender_name ?? item.sender_email
        MXHaptics.shared.screeningChoice()
        withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
            screen.hide(item.message_id)
        }
        Task {
            await store.moveMessage(messageID: item.message_id, toMode: mode, senderRule: false, label: name)
        }
    }

    @ViewBuilder
    private func taughtTab(actions: ModeActions) -> some View {
        let items = corrections
        if items.isEmpty {
            MXEmptyState(
                title: "Nothing taught yet.",
                next: "When you move an email or a sender, it shows here with Undo."
            )
        } else {
            MXSectionHeader("What you taught", count: items.count)
            ForEach(items) { correction in
                correctionRow(correction, actions: actions)
            }
        }
    }

    private func correctionRow(_ correction: MxrCorrectionItem, actions: ModeActions) -> some View {
        let undone = correction.undone_at != nil || undoneCorrections.contains(correction.id)
        let title = "Moved \(correction.sender_email) to \(ModeText.modeTitle(correction.to_mode))"
        let meta = ModeText.joined([
            MXDate.received(correction.created_at),
            correction.rule ?? (correction.scope == "sender" ? "sender rule" : "this email")
        ])
        return HStack(alignment: .center, spacing: MXSpace.leadGap) {
            MXIcon(ModeText.modeGlyph(correction.to_mode), size: .row)
                .foregroundStyle(undone ? theme.text3 : theme.text2)
                .frame(width: MXSpace.leadW)
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                Text(title)
                    .mxFont(.body)
                    .foregroundStyle(undone ? theme.text3 : theme.text1)
                    .lineLimit(2)
                if let meta {
                    Text(meta)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .lineLimit(1)
                }
            }
            Spacer(minLength: MXSpace.s)
            if undone {
                Text("Undone")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
            } else if actions.canTriage {
                if undoingCorrection == correction.id {
                    ProgressView().tint(theme.signal)
                        .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                } else {
                    Button("Undo") { undo(correction, actions: actions) }
                        .buttonStyle(MXQuietButtonStyle(tone: .signal))
                        .disabled(undoingCorrection != nil)
                }
            }
        }
        .padding(.horizontal, MXSpace.rowX)
        .padding(.vertical, MXSpace.xs)
        .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    private func undo(_ correction: MxrCorrectionItem, actions: ModeActions) {
        if store.isSampleMode {
            MXHaptics.shared.undo()
            undoneCorrections.insert(correction.id)
            actions.toast("Undone: \(ModeText.modeTitle(correction.to_mode)) for \(correction.sender_email)", glyph: MXGlyph.undo.systemName)
            return
        }
        undoingCorrection = correction.id
        let store = self.store
        Task {
            defer { undoingCorrection = nil }
            do {
                try await store.api.undoMove(correctionID: correction.id)
                MXHaptics.shared.undo()
                undoneCorrections.insert(correction.id)
                actions.toast("Undone: \(ModeText.modeTitle(correction.to_mode)) for \(correction.sender_email)", glyph: MXGlyph.undo.systemName)
                await store.refreshAll()
            } catch {
                actions.failed("Could not undo this. The daemon may no longer allow it.")
            }
        }
    }

    private func markArrivalsVisited() async {
        guard !markedVisit, !store.isSampleMode, !store.isOffline else { return }
        markedVisit = true
        if let fresh = try? await store.api.fetchArrivals(accountID: store.selectedAccountID, markSeen: true) {
            store.arrivalsData = fresh
        }
    }

    private func loadList() async {
        guard !store.isSampleMode, let arrivals, arrivals.total > 0 else { return }
        do {
            list = try await store.api.fetchArrivalsList(accountID: store.selectedAccountID, limit: listLimit)
            listFailed = false
        } catch is CancellationError {
            return
        } catch {
            listFailed = list == nil
        }
    }
}
