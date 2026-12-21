import SwiftUI

public struct UpdatesView: View {
    private struct Digest {
        let onTheWay: [MxrUpdateLine]
        let needsALook: [MxrUpdateLine]
        let changed: [MxrUpdateLine]
        let routine: [MxrUpdateLine]

        var all: [MxrUpdateLine] { onTheWay + needsALook + changed + routine }
        var isEmpty: Bool { all.isEmpty }
        var updateCount: Int { all.reduce(0) { $0 + max(Int($1.count), 1) } }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @State private var screen = ModeScreenState()
    @State private var expandedIDs: Set<String> = []
    @State private var routineFolded = true
    @State private var sinceFolded = false
    @State private var showsLetGoProof = false
    @State private var isLettingGo = false
    @State private var showsAbout = false
    @State private var loadFailed = false

    private let onNavigate: (AppRoute) -> Void

    public init(onNavigate: @escaping (AppRoute) -> Void) {
        self.onNavigate = onNavigate
    }

    private var digest: Digest? {
        guard let data = store.updatesData else { return nil }
        let all = data.needs_a_look + data.changed + data.routine
        return Digest(
            onTheWay: all.filter { $0.tracker != nil },
            needsALook: data.needs_a_look.filter { $0.tracker == nil },
            changed: data.changed.filter { $0.tracker == nil },
            routine: data.routine.filter { $0.tracker == nil }
        )
    }

    private var headerDetail: String? {
        guard let data = store.updatesData else { return nil }
        let lines = digest?.all.count ?? 0
        if lines == 0 { return data.cut.label }
        let sources = Set(digest?.all.map(\.source_key) ?? []).count
        let updates = digest?.updateCount ?? 0
        return "\(data.cut.label) · \(updates) \(updates == 1 ? "update" : "updates") from \(sources) \(sources == 1 ? "source" : "sources")"
    }

    public var body: some View {
        @Bindable var sheets = screen
        let actions = ModeActions(store: store)
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ModeRootHeader("Updates", detail: headerDetail)
                ModeCodeBanners(codes: store.codes)
                if let digest, let data = store.updatesData {
                    if digest.isEmpty && data.since.lines.isEmpty {
                        MXEmptyState(
                            title: emptyTitle(data),
                            next: data.cut.next_label.isEmpty ? nil : "Next digest at \(data.cut.next_label).",
                            lowTidePlace: "updates"
                        )
                    } else {
                        if digest.isEmpty {
                            MXEmptyState(
                                title: emptyTitle(data),
                                next: data.cut.next_label.isEmpty ? nil : "Next digest at \(data.cut.next_label).",
                                lowTidePlace: "updates"
                            )
                        }
                        sections(digest, data: data, actions: actions)
                    }
                } else if loadFailed {
                    MXErrorState(
                        title: "Could not load Updates.",
                        stillWorks: "Your other modes still work.",
                        fixTitle: "Try again",
                        onFix: { Task { await load() } }
                    )
                } else {
                    MXSkeletonList(isLoading: true, rowCount: 6) { EmptyView() }
                }
            }
            .padding(.bottom, 140)
            .environment(swipeCoordinator)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .refreshable { await store.triggerServerSync() }
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ModeRootToolbar(onManageAccounts: nil) {
                if actions.canTriage, let digest, !digest.isEmpty {
                    Button("Let go of this digest") { showsLetGoProof = true }
                }
                Button("Sync now") { Task { await store.triggerServerSync() } }
                Button("About this page") { showsAbout = true }
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .mxLowTideWork(place: "updates", hasWork: !(digest?.isEmpty ?? true))
        .task {
            await load()
        }
        .onAppear {
            if store.updatesData != nil {
                Task { await load() }
            }
        }
        .sheet(item: $sheets.tuneLine) { line in
            TuneSourceSheet(line: line) { setting, label in
                Task { await actions.tune(line, setting: setting, label: label) }
            }
        }
        .sheet(isPresented: $showsLetGoProof) {
            if let digest, let data = store.updatesData {
                MXProofSheet(
                    title: "Let go of \(digest.updateCount) \(digest.updateCount == 1 ? "update" : "updates")",
                    explanation: "These leave Updates. They stay in Inbox and search.",
                    items: digest.all.map { line in
                        MXProofItem(
                            id: line.id,
                            primary: line.source_name,
                            secondary: line.fact,
                            trailing: line.time_label ?? MXDate.compact(line.latest_at)
                        )
                    },
                    applyTitle: "Let go of \(digest.updateCount)",
                    isApplying: isLettingGo,
                    onApply: { letGoDigest(data: data, count: digest.updateCount, actions: actions) },
                    onCancel: { showsLetGoProof = false }
                )
            }
        }
        .alert("About this page", isPresented: $showsAbout) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(aboutText)
        }
    }

    private var aboutText: String {
        let header = store.updatesData?.header.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return header.isEmpty ? "Notifications gathered twice a day. One line per source says the thing." : header
    }

    private func emptyTitle(_ data: MxrUpdatesDigestData) -> String {
        if let empty = data.empty_state, !empty.isEmpty { return empty }
        return "This digest is let go."
    }

    @ViewBuilder
    private func sections(_ digest: Digest, data: MxrUpdatesDigestData, actions: ModeActions) -> some View {
        if !digest.onTheWay.isEmpty {
            MXSectionHeader("On the way")
            ForEach(digest.onTheWay) { line in lineRow(line, actions: actions) }
        }
        if !digest.needsALook.isEmpty {
            MXSectionHeader("Needs a look", count: digest.needsALook.count)
            ForEach(digest.needsALook) { line in lineRow(line, actions: actions) }
        }
        if !digest.changed.isEmpty {
            MXSectionHeader("Changed", count: digest.changed.count)
            ForEach(digest.changed) { line in lineRow(line, actions: actions) }
        }
        if !digest.routine.isEmpty {
            let sources = Set(digest.routine.map(\.source_key)).count
            MXSectionHeader(
                "Routine",
                detail: "\(sources) \(sources == 1 ? "source" : "sources")",
                isFolded: routineFolded
            ) {
                withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) { routineFolded.toggle() }
            }
            if !routineFolded {
                ForEach(digest.routine) { line in lineRow(line, actions: actions) }
            }
        }
        if !data.since.lines.isEmpty {
            let title = data.since.label.isEmpty ? "Arriving for \(data.cut.next_label)" : data.since.label
            MXSectionHeader(
                title,
                count: Int(data.since.message_count),
                isFolded: sinceFolded
            ) {
                withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) { sinceFolded.toggle() }
            }
            if !sinceFolded {
                ForEach(data.since.lines) { line in lineRow(line, actions: actions) }
            }
        }
        if let hidden = data.hidden_line, !hidden.isEmpty {
            Text(hidden)
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.m)
        }
        if let expired = data.expired_line, !expired.isEmpty {
            Text(expired)
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.xs)
        }
        if actions.canTriage && !digest.isEmpty {
            MXHairline()
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.xl)
            MXSecondaryButton("Let go of this digest", glyph: .letGo, fullWidth: true) {
                showsLetGoProof = true
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.l)
        }
    }

    private func lineRow(_ line: MxrUpdateLine, actions: ModeActions) -> some View {
        let edges = lineEdges(line, actions: actions)
        let expanded = expandedIDs.contains(line.id)
        let time = line.time_label ?? MXDate.compact(line.latest_at)
        return MXSwipeRow(id: line.id, leading: edges.leading, trailing: edges.trailing) {
            VStack(alignment: .leading, spacing: 0) {
                Button {
                    withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                        if expanded {
                            expandedIDs.remove(line.id)
                        } else {
                            expandedIDs.insert(line.id)
                        }
                    }
                } label: {
                    if let tracker = line.tracker {
                        MXRow(
                            primary: line.fact,
                            secondary: ModeText.joined([line.source_name, tracker.detail, tracker.tracking_number]),
                            isUnread: line.unread ?? false,
                            isLit: expanded,
                            primaryLineLimit: 2,
                            secondaryLineLimit: 2,
                            status: tracker.state_label,
                            statusTone: isDelivered(tracker) ? .ok : .secondary,
                            accessibilityLabel: ModeText.joined([line.fact, tracker.state_label, line.source_name, tracker.detail, time])
                        ) {
                            MXIcon(.archive, size: .row)
                                .foregroundStyle(theme.text2)
                        } trail: {
                            if store.isMixingAccounts {
                                MXAccountMark(tag: store.accountTag(for: line.account_id), slot: store.accountSlot(for: line.account_id))
                            }
                            MXRowTime(time)
                        }
                    } else {
                        MXRow(
                            primary: line.source_name,
                            secondary: line.fact,
                            isUnread: line.unread ?? false,
                            isLit: expanded,
                            count: line.count > 1 ? Int(line.count) : nil,
                            primaryLineLimit: 2,
                            secondaryLineLimit: 2,
                            accessibilityLabel: ModeText.joined([
                                line.source_name,
                                (line.unread ?? false) ? "Unseen" : nil,
                                line.fact,
                                time
                            ])
                        ) {
                            MXAvatar(name: line.source_name)
                        } trail: {
                            if store.isMixingAccounts {
                                MXAccountMark(tag: store.accountTag(for: line.account_id), slot: store.accountSlot(for: line.account_id))
                            }
                            MXRowTime(time)
                        }
                    }
                }
                .buttonStyle(.mxRow)
                .accessibilityValue(expanded ? "Expanded" : "Folded")
                if expanded {
                    peek(line, actions: actions)
                        .transition(.opacity)
                }
            }
        }
        .contextMenu {
            MXSwipeActionButtons(leading: edges.leading, trailing: edges.trailing)
            if let threadID = line.latest_thread_id ?? line.thread_ids.first {
                Button {
                    let index = line.thread_ids.firstIndex(of: threadID) ?? 0
                    onNavigate(.thread(threadID: threadID, listThreadIDs: line.thread_ids, index: index))
                } label: {
                    Label("Open email", systemImage: MXGlyph.inbox.systemName)
                }
            }
            Button {
                openSender(line)
            } label: {
                Label("About this sender", systemImage: MXGlyph.sender.systemName)
            }
            if actions.canTriage && (line.unread ?? false) && !line.message_ids.isEmpty {
                Button {
                    screen.tuneLine = line
                } label: {
                    Label("Tune \(line.source_name)", systemImage: MXGlyph.tune.systemName)
                }
            }
        }
    }

    private func openSender(_ line: MxrUpdateLine) {
        onNavigate(.sender(email: line.sender_email, accountID: line.account_id, name: line.source_name))
    }

    private func isDelivered(_ tracker: MxrUpdateTracker) -> Bool {
        tracker.state == "delivered" || tracker.outcome == "delivered"
    }

    private func peek(_ line: MxrUpdateLine, actions: ModeActions) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            if !line.source_name.isEmpty {
                Text(line.source_name)
                    .mxFont(.meta, weight: 600, mono: false)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Text(line.fact)
                .mxFont(.reading)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            if let tracker = line.tracker,
               let details = ModeText.joined([
                   tracker.state_label,
                   tracker.detail,
                   tracker.tracking_number.map { "Tracking: \($0)" },
                   tracker.order_number.map { "Order: \($0)" }
               ]),
               !details.isEmpty {
                Text(details)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
            if !ModeText.reason(line.why).isEmpty {
                MXWhyHereLine(modeGlyph: .updates, reason: ModeText.reason(line.why))
            }
            Text(MXDate.received(line.latest_at))
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
            MailFlowLayout(spacing: MXSpace.xs) {
                if let threadID = line.latest_thread_id ?? line.thread_ids.first {
                    MXQuietButton("Open email", glyph: .inbox, tone: .signal) {
                        let index = line.thread_ids.firstIndex(of: threadID) ?? 0
                        onNavigate(.thread(threadID: threadID, listThreadIDs: line.thread_ids, index: index))
                    }
                    .fixedSize()
                }
                if actions.canTriage {
                    MXQuietButton("Done", glyph: .check, tone: .secondary) {
                        Task { await actions.letGoSource(line) }
                    }
                    .fixedSize()
                }
                if actions.canTriage && (line.unread ?? false) && !line.message_ids.isEmpty {
                    MXQuietButton("Mark seen", glyph: .seen, tone: .secondary) {
                        Task { await actions.markSeen(line) }
                    }
                    .fixedSize()
                }
                MXQuietButton("Sender", glyph: .sender) {
                    openSender(line)
                }
                .accessibilityIdentifier("updates.sender.\(line.id)")
                .fixedSize()
            }
            .padding(.leading, -MXSpace.s)
        }
        .padding(.leading, MXSpace.rowX + MXSpace.leadW + MXSpace.leadGap)
        .padding(.trailing, MXSpace.rowX)
        .padding(.bottom, MXSpace.m)
    }

    private func lineEdges(_ line: MxrUpdateLine, actions: ModeActions) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        guard actions.canTriage else { return (nil, nil) }
        let screen = self.screen
        let done = MXSwipeAction(id: "let-go", title: "Done", glyph: .check, tone: .signal) {
            Task { await actions.letGoSource(line) }
        }
        if line.unread ?? false, !line.message_ids.isEmpty {
            let seen = MXSwipeAction(id: "seen", title: "Mark seen", glyph: .seen, tone: .neutral, removesRow: false) {
                Task { await actions.markSeen(line) }
            }
            return (nil, MXSwipeEdge(short: done, long: seen))
        }
        let tune = MXSwipeAction(id: "tune", title: "Tune \(line.source_name)", glyph: .tune, tone: .neutral, opensSheet: true) {
            screen.tuneLine = line
        }
        return (nil, MXSwipeEdge(short: done, long: tune))
    }

    private func load() async {
        guard !store.isSampleMode else { return }
        do {
            store.updatesData = try await store.api.fetchUpdates(accountID: store.selectedAccountID)
            loadFailed = false
        } catch is CancellationError {
            return
        } catch {
            loadFailed = store.updatesData == nil
        }
    }

    private func letGoDigest(data: MxrUpdatesDigestData, count: Int, actions: ModeActions) {
        guard !isLettingGo else { return }
        let store = self.store
        let title = "Let go of \(count) \(count == 1 ? "update" : "updates")"
        if store.isSampleMode {
            actions.removeUpdateLinesLocally { _ in true }
            showsLetGoProof = false
            actions.toast(title, glyph: MXGlyph.letGo.systemName, undo: actions.restoreSample())
            return
        }
        isLettingGo = true
        Task {
            defer { isLettingGo = false }
            do {
                let result = try await store.api.letGoUpdates(
                    accountID: store.selectedAccountID,
                    sourceKey: nil,
                    cut: data.cut.at,
                    selectionToken: data.selection_token.isEmpty ? nil : data.selection_token,
                    dryRun: false
                )
                actions.removeUpdateLinesLocally { _ in true }
                showsLetGoProof = false
                let message = result.line.isEmpty ? title : result.line
                if let mutationID = result.mutation_id {
                    actions.toast(message, glyph: MXGlyph.letGo.systemName) {
                        _ = try? await store.api.undoMutation(mutationID: mutationID)
                        await store.refreshSecondaryModes()
                    }
                } else {
                    actions.toast(message, glyph: MXGlyph.letGo.systemName)
                }
                await store.refreshSecondaryModes()
            } catch {
                showsLetGoProof = false
                actions.failed("Could not let go of this digest. Nothing changed.")
                await store.refreshSecondaryModes()
            }
        }
    }
}

private struct TuneSourceSheet: View {
    private struct Option: Identifiable {
        let id: String
        let title: String
        let detail: String
    }

    let line: MxrUpdateLine
    let onPick: (String, String) -> Void

    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    private let options: [Option] = [
        Option(id: "every_digest", title: "Every digest", detail: "Show every update from this source."),
        Option(id: "changes_only", title: "Changes only", detail: "Only when something changed or needs a look."),
        Option(id: "breakthrough", title: "Needs a look", detail: "Always at the top, with a suggested to do."),
        Option(id: "muted", title: "Hide", detail: "Never in the digest. Mail still reaches Archive and search.")
    ]

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 0) {
                Text("Applies to future mail from \(line.source_name). It shows in What you taught.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.vertical, MXSpace.l)
                MXHairline()
                ForEach(options) { option in
                    Button {
                        MXHaptics.shared.screeningChoice()
                        dismiss()
                        if option.id != line.setting {
                            onPick(option.id, option.title)
                        }
                    } label: {
                        HStack(alignment: .center, spacing: MXSpace.m) {
                            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                                Text(option.title)
                                    .mxFont(.bodyStrong)
                                    .foregroundStyle(theme.text1)
                                Text(option.detail)
                                    .mxFont(.meta)
                                    .foregroundStyle(theme.text2)
                            }
                            Spacer(minLength: MXSpace.s)
                            if option.id == line.setting {
                                MXIcon(.check, size: .row)
                                    .foregroundStyle(theme.signal)
                            }
                        }
                        .padding(.horizontal, MXSpace.pageX)
                        .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.mxRow)
                    .accessibilityAddTraits(option.id == line.setting ? .isSelected : [])
                }
                Spacer()
            }
            .background(theme.inkOverlay.ignoresSafeArea())
            .mxInlineTitle("Tune \(line.source_name)")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(theme.text2)
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
