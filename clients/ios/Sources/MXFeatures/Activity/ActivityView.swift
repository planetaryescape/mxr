import SwiftUI

enum ActivityText {
    static let words: [String: String] = [
        "mail.archive": "Archived",
        "mail.trash": "Moved to Trash",
        "mail.star": "Starred",
        "mail.unstar": "Unstarred",
        "mail.read": "Marked read",
        "mail.unread": "Marked unread",
        "mail.snooze": "Snoozed",
        "mail.unsnooze": "Woke a snoozed conversation",
        "mail.label": "Added a label",
        "mail.unlabel": "Removed a label",
        "mail.move": "Moved",
        "mail.mark_spam": "Marked as spam",
        "mail.send": "Sent",
        "mail.reply": "Replied",
        "mail.forward": "Forwarded",
        "mail.route": "Routed a sender",
        "mail.unsubscribe": "Unsubscribed",
        "mail.unsubscribe_purge": "Unsubscribed and cleared old mail",
        "mail.unsubscribe_page": "Opened an unsubscribe page",
        "mail.calendar_rsvp": "Answered an invite",
        "draft.create": "Started a draft",
        "draft.save": "Saved a draft",
        "draft.update": "Edited a draft",
        "draft.discard": "Discarded a draft",
        "account.add": "Added an account",
        "account.remove": "Removed an account",
        "account.rename": "Renamed an account",
        "account.signin": "Signed in to an account",
        "account.sync": "Synced an account",
        "app.start": "mxr started",
        "app.stop": "mxr stopped",
        "activity.paused": "Paused recording",
        "activity.resumed": "Resumed recording",
        "activity.exported": "Exported activity",
        "activity.pruned": "Pruned old activity",
        "activity.redacted": "Redacted entries",
        "desk.done": "Finished here",
        "desk.later": "Put off until later",
        "message.pin": "Pinned a message",
        "message.unpin": "Unpinned a message",
        "messages.got_it": "Marked a conversation as handled"
    ]

    static func describe(_ action: String) -> String {
        if let known = words[action] { return known }
        let plain = action
            .replacingOccurrences(of: "[._]+", with: " ", options: .regularExpression)
            .trimmingCharacters(in: .whitespaces)
        guard let first = plain.first else { return action }
        return first.uppercased() + plain.dropFirst()
    }

    static func isPaused(_ marker: MxrActivityEntry?, now: Date = .now) -> Bool {
        guard let marker, marker.action == "activity.paused" else { return false }
        if case .object(let context)? = marker.context, case .number(let until)? = context["until"] {
            return until > now.timeIntervalSince1970 * 1000
        }
        return true
    }

    static func target(_ entry: MxrActivityEntry) -> String? {
        guard let kind = entry.target_kind else { return nil }
        guard let id = entry.target_id, !id.isEmpty else { return kind }
        return "\(kind) \(id.prefix(12))"
    }

    static func detail(_ entry: MxrActivityEntry) -> String? {
        if entry.redacted { return "Redacted" }
        guard let context = entry.context?.plainText, !context.isEmpty else { return nil }
        return String(context.prefix(120))
    }

    static func secondary(_ entry: MxrActivityEntry) -> String? {
        ModeText.joined([entry.source, target(entry), detail(entry)])
    }
}

public struct ActivityView: View {
    enum Window: String, CaseIterable, Hashable {
        case hour = "1h"
        case day = "24h"
        case week = "7d"
        case month = "30d"
        case all = "All"

        var seconds: TimeInterval? {
            switch self {
            case .hour: 3_600
            case .day: 86_400
            case .week: 7 * 86_400
            case .month: 30 * 86_400
            case .all: nil
            }
        }

        func since(now: Date = .now) -> Date? {
            seconds.map { now.addingTimeInterval(-$0) }
        }
    }

    private struct LoadKey: Hashable {
        let window: Window
        let query: String
    }

    private struct RedactPreview: Identifiable {
        let id = UUID()
        let entries: [MxrActivityEntry]
        let count: Int
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var load: ModeLoad<[MxrActivityEntry]> = .loading
    @State private var nextCursor: MxrActivityCursor?
    @State private var isLoadingMore = false
    @State private var window: Window = .day
    @State private var queryText = ""
    @State private var submittedQuery = ""
    @State private var isPaused: Bool?
    @State private var isChangingRecording = false
    @State private var isSelecting = false
    @State private var selected: Set<Int64> = []
    @State private var preview: RedactPreview?
    @State private var isPreparing = false
    @State private var isRedacting = false
    @State private var permission: MxrPermissionRequired?
    @State private var permissionAfterPreview: MxrPermissionRequired?
    @State private var undoing: Set<Int64> = []

    private let onManageAccounts: (() -> Void)?
    private let embedded: Bool

    public init(onManageAccounts: (() -> Void)? = nil, embedded: Bool = false) {
        self.onManageAccounts = onManageAccounts
        self.embedded = embedded
    }

    private var entries: [MxrActivityEntry] { load.value ?? [] }

    public var body: some View {
        if embedded {
            page
        } else {
            page
                .navigationTitle("")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ModeRootToolbar(onManageAccounts: onManageAccounts) { pageMenuItems }
                }
                .mxOfflineBanner(store.offlineBannerMessage)
        }
    }

    private var page: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if embedded {
                    embeddedHeader
                } else {
                    ModeRootHeader("Activity", detail: headerDetail)
                }
                windowChips
                searchBox
                if isSelecting { selectionBar }
                content
            }
            .padding(.bottom, 140)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .refreshable { await reload() }
        .task(id: LoadKey(window: window, query: submittedQuery)) { await reload(resetting: true) }
        .permissionSheet($permission)
        .sheet(item: $preview, onDismiss: showPermissionAfterPreview) { preview in
            MXProofSheet(
                title: "Redact \(ModeCount.plural(preview.count, "entry", "entries"))",
                explanation: "Their details are removed for good. The entries stay as a record that something happened.",
                items: preview.entries.map { entry in
                    MXProofItem(
                        id: String(entry.id),
                        primary: ActivityText.describe(entry.action),
                        secondary: ActivityText.secondary(entry),
                        trailing: MXDate.compact(entry.date)
                    )
                },
                totalCount: preview.count,
                applyTitle: "Redact \(preview.count)",
                isApplying: isRedacting,
                onApply: { Task { await commitRedaction(preview) } },
                onCancel: { self.preview = nil }
            )
        }
    }

    @ViewBuilder
    private var pageMenuItems: some View {
        if let isPaused {
            Button {
                guard canManageRecording() else { return }
                Task { await setRecording(paused: !isPaused) }
            } label: {
                Label(isPaused ? "Resume recording" : "Pause recording", systemImage: (isPaused ? MXGlyph.resume : MXGlyph.pause).systemName)
            }
            .disabled(isChangingRecording)
        }
        Button(isSelecting ? "Stop selecting" : "Select to redact") {
            guard isSelecting || canManageRecording() else { return }
            isSelecting.toggle()
            selected.removeAll()
        }
        .disabled(entries.isEmpty)
        Button("Refresh") { Task { await reload() } }
    }

    private var embeddedHeader: some View {
        HStack(alignment: .top, spacing: MXSpace.s) {
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                Text("A record of what you did in mxr. It stays on the computer that runs mxr.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
                if let headerDetail {
                    Text(headerDetail)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                }
            }
            Spacer(minLength: MXSpace.s)
            Menu {
                pageMenuItems
            } label: {
                MXIcon(.more, size: .toolbar)
                    .foregroundStyle(theme.text2)
                    .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Activity menu")
            .accessibilityIdentifier("activity.menu")
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.s)
    }

    private var headerDetail: String? {
        guard load.value != nil else { return nil }
        let count = ModeCount.plural(entries.count, "entry", "entries")
        return isPaused == true ? "\(count) · Recording paused" : count
    }

    private var windowChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: MXSpace.s) {
                ForEach(Window.allCases, id: \.self) { option in
                    MXFilterChip(option.rawValue, isOn: window == option) {
                        window = option
                    }
                    .accessibilityIdentifier("activity.window.\(option.rawValue)")
                }
            }
            .padding(.horizontal, MXSpace.pageX)
        }
        .padding(.vertical, MXSpace.s)
    }

    private var searchBox: some View {
        HStack(spacing: MXSpace.s) {
            MXIcon(.search, size: .row)
                .foregroundStyle(theme.text3)
            TextField("Search activity", text: $queryText)
                .mxFont(.body)
                .foregroundStyle(theme.text1)
                .submitLabel(.search)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .onSubmit { submittedQuery = queryText.trimmingCharacters(in: .whitespaces) }
                .accessibilityIdentifier("activity.search")
            if !queryText.isEmpty {
                Button {
                    queryText = ""
                    submittedQuery = ""
                } label: {
                    MXIcon(.close, size: .meta)
                        .foregroundStyle(theme.text3)
                        .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
            }
        }
        .padding(.leading, MXSpace.m)
        .frame(minHeight: MXHit.min)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                .fill(theme.inkLamp)
        )
        .padding(.horizontal, MXSpace.pageX)
        .padding(.bottom, MXSpace.s)
    }

    private var selectionBar: some View {
        HStack(spacing: MXSpace.s) {
            Text(selected.isEmpty ? "Tap entries to select" : "\(selected.count) selected")
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
            Spacer(minLength: MXSpace.s)
            Button(selected.count == entries.count ? "Clear" : "Select all") {
                if selected.count == entries.count {
                    selected.removeAll()
                } else {
                    selected = Set(entries.map(\.id))
                }
            }
            .buttonStyle(MXQuietButtonStyle(tone: .secondary))
            Button("Redact") { Task { await prepareRedaction() } }
                .buttonStyle(MXQuietButtonStyle(tone: .danger))
                .disabled(selected.isEmpty || isPreparing)
                .accessibilityIdentifier("activity.redact")
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.xs)
    }

    @ViewBuilder
    private var content: some View {
        switch load {
        case .loading:
            MXSkeletonList(isLoading: true, rowCount: 8) { EmptyView() }
        case .failed(let error):
            ModeLoadFailureView(place: "Activity", error: error) { Task { await reload() } }
        case .loaded:
            if entries.isEmpty {
                MXEmptyState(
                    title: "No activity in this window.",
                    next: "Try a wider time range. mxr records actions as you use it."
                )
            } else {
                ForEach(entries) { entry in entryRow(entry) }
                if nextCursor != nil {
                    Button {
                        Task { await loadMore() }
                    } label: {
                        Text(isLoadingMore ? "Loading" : "Show older")
                            .frame(maxWidth: .infinity, minHeight: MXHit.min)
                    }
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    .disabled(isLoadingMore)
                    .padding(.horizontal, MXSpace.pageX)
                    .accessibilityIdentifier("activity.more")
                }
            }
        }
    }

    @ViewBuilder
    private func entryRow(_ entry: MxrActivityEntry) -> some View {
        let isChecked = selected.contains(entry.id)
        let row = MXRow(
            primary: ActivityText.describe(entry.action),
            secondary: ActivityText.secondary(entry),
            isUnread: !entry.redacted,
            isSelected: isSelecting && isChecked,
            accessibilityLabel: ModeText.joined([ActivityText.describe(entry.action), ActivityText.secondary(entry), MXDate.received(entry.date)])
        ) {
            if isSelecting {
                MXCheckbox(isChecked: isChecked, label: isChecked ? "Deselect" : "Select") { toggle(entry.id) }
            } else {
                MXIcon(.activity, size: .row)
                    .foregroundStyle(entry.redacted ? theme.text3 : theme.text2)
            }
        } trail: {
            HStack(spacing: MXSpace.xs) {
                if !isSelecting, entry.mutation_id != nil {
                    Button("Undo") { Task { await undo(entry) } }
                        .buttonStyle(MXQuietButtonStyle(tone: .signal))
                        .disabled(undoing.contains(entry.id))
                        .accessibilityLabel("Undo \(ActivityText.describe(entry.action))")
                        .accessibilityIdentifier("activity.undo.\(entry.id)")
                }
                MXRowTime(MXDate.compact(entry.date))
            }
        }
        if isSelecting {
            Button { toggle(entry.id) } label: { row }
                .buttonStyle(.mxRow)
                .accessibilityIdentifier("activity.row.\(entry.id)")
        } else {
            row.accessibilityIdentifier("activity.row.\(entry.id)")
        }
    }

    private func toggle(_ id: Int64) {
        if selected.contains(id) {
            selected.remove(id)
        } else {
            selected.insert(id)
        }
    }

    private func prepareRedaction() async {
        let chosen = entries.filter { selected.contains($0.id) }
        guard !chosen.isEmpty else { return }
        if store.isSampleMode {
            preview = RedactPreview(entries: chosen, count: chosen.count)
            return
        }
        isPreparing = true
        defer { isPreparing = false }
        do {
            let result = try await store.api.redactActivity(ids: chosen.map(\.id), dryRun: true)
            guard result.count > 0 else {
                ModeFeedback.failed(store, "Nothing to redact. Those entries are already redacted.")
                return
            }
            preview = RedactPreview(entries: chosen, count: Int(result.count))
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
            } else {
                ModeFeedback.failed(store, "Could not check the entries to redact.")
            }
        }
    }

    private func commitRedaction(_ preview: RedactPreview) async {
        let ids = preview.entries.map(\.id)
        if store.isSampleMode {
            self.preview = nil
            finishSelecting()
            ModeFeedback.done(store, "Redacted \(ModeCount.plural(preview.count, "entry", "entries"))", glyph: .check)
            return
        }
        isRedacting = true
        defer { isRedacting = false }
        do {
            let result = try await store.api.redactActivity(ids: ids, dryRun: false)
            self.preview = nil
            finishSelecting()
            ModeFeedback.done(store, "Redacted \(ModeCount.plural(result.count, "entry", "entries"))", glyph: .check)
            await reload()
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permissionAfterPreview = needed
                self.preview = nil
            } else {
                ModeFeedback.failed(store, "Could not redact those entries.")
            }
        }
    }

    private func undo(_ entry: MxrActivityEntry) async {
        guard let mutationID = entry.mutation_id, canTriage() else { return }
        let label = ActivityText.describe(entry.action)
        if store.isSampleMode {
            ModeFeedback.done(store, "Undone: \(label)", glyph: .undo)
            return
        }
        undoing.insert(entry.id)
        defer { undoing.remove(entry.id) }
        do {
            try await store.api.undoMutation(mutationID: mutationID)
            MXHaptics.shared.undo()
            ModeFeedback.done(store, "Undone: \(label)", glyph: .undo)
            await store.refreshAll()
            await reload()
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
            } else {
                ModeFeedback.failed(store, "Could not undo it. It may be too late to undo.")
                await reload()
            }
        }
    }

    private func finishSelecting() {
        selected.removeAll()
        isSelecting = false
    }

    private func setRecording(paused: Bool) async {
        if store.isSampleMode {
            isPaused = paused
            ModeFeedback.done(store, paused ? "Recording paused" : "Recording resumed", glyph: paused ? .pause : .resume)
            return
        }
        isChangingRecording = true
        defer { isChangingRecording = false }
        do {
            try await store.api.setActivityRecording(paused: paused)
            isPaused = paused
            ModeFeedback.done(store, paused ? "Recording paused" : "Recording resumed", glyph: paused ? .pause : .resume)
            await reload()
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
            } else {
                ModeFeedback.failed(store, paused ? "Could not pause recording." : "Could not resume recording.")
            }
        }
    }

    private func showPermissionAfterPreview() {
        guard let needed = permissionAfterPreview else { return }
        permissionAfterPreview = nil
        permission = needed
    }

    private func canManageRecording() -> Bool {
        guard store.hasCapability(MxrRemoteCapability.admin) else {
            permission = store.permissionNeeded(MxrRemoteCapability.admin)
            return false
        }
        return true
    }

    private func canTriage() -> Bool {
        guard store.hasCapability(MxrRemoteCapability.triage) else {
            permission = store.permissionNeeded(MxrRemoteCapability.triage)
            return false
        }
        return true
    }

    private func query(cursor: MxrActivityCursor? = nil) -> MxrActivityQuery {
        MxrActivityQuery(
            since: window.since(),
            query: submittedQuery.isEmpty ? nil : submittedQuery,
            limit: 100,
            cursor: cursor
        )
    }

    private func sampleEntries() -> [MxrActivityEntry] {
        let since = window.since()
        let needle = submittedQuery.lowercased()
        return SampleMailboxProvider.activity().filter { entry in
            if let since, entry.date < since { return false }
            guard !needle.isEmpty else { return true }
            let haystack = [entry.action, ActivityText.describe(entry.action), ActivityText.secondary(entry) ?? ""]
                .joined(separator: " ")
                .lowercased()
            return haystack.contains(needle)
        }
    }

    private func reload(resetting: Bool = false) async {
        if store.isSampleMode {
            load = .loaded(sampleEntries())
            nextCursor = nil
            if isPaused == nil { isPaused = false }
            return
        }
        if resetting || load.value == nil { load = .loading }
        do {
            let page = try await store.api.fetchActivity(query())
            load = .loaded(page.entries)
            nextCursor = page.next_cursor
            selected.formIntersection(Set(page.entries.map(\.id)))
        } catch is CancellationError {
            return
        } catch {
            if load.value == nil {
                load = .failed(ModeLoadError(error, isOffline: store.isOffline))
            } else {
                ModeFeedback.failed(store, "Could not refresh Activity.")
            }
            return
        }
        await loadRecordingState()
    }

    private func loadRecordingState() async {
        do {
            let marker = try await store.api.fetchActivity(
                MxrActivityQuery(actions: ["activity.paused", "activity.resumed"], limit: 1)
            )
            isPaused = ActivityText.isPaused(marker.entries.first)
        } catch {
            isPaused = nil
        }
    }

    private func loadMore() async {
        guard let cursor = nextCursor, !isLoadingMore else { return }
        isLoadingMore = true
        defer { isLoadingMore = false }
        do {
            let page = try await store.api.fetchActivity(query(cursor: cursor))
            let known = Set(entries.map(\.id))
            load = .loaded(entries + page.entries.filter { !known.contains($0.id) })
            nextCursor = page.next_cursor
        } catch {
            ModeFeedback.failed(store, "Could not load older activity.")
        }
    }
}
