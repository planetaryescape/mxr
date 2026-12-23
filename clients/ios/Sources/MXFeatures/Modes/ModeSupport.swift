import SwiftUI
import UIKit

enum ModeText {
    static func reason(_ raw: String) -> String {
        var text = MXWhyHereLine.cleanReason(raw)
        while text.hasSuffix(".") {
            text.removeLast()
        }
        return text
    }

    static func modeTitle(_ mode: String) -> String {
        switch mode.lowercased() {
        case "messages", "people": "Messages"
        case "todo", "todos": "To do"
        case "updates": "Updates"
        case "reading": "Reading"
        case "archive", "records": "Archive"
        case "inbox": "Inbox"
        default: mode.capitalized
        }
    }

    static func modeGlyph(_ mode: String) -> MXGlyph {
        switch mode.lowercased() {
        case "messages", "people": .messages
        case "todo", "todos": .todo
        case "updates": .updates
        case "reading": .reading
        case "archive", "records": .archive
        default: .inbox
        }
    }

    static func spacedCode(_ raw: String) -> String {
        let compact = raw.filter { !$0.isWhitespace }
        guard compact.count > 4 else { return compact }
        var out = ""
        for (index, character) in compact.enumerated() {
            if index > 0 && index % 3 == 0 {
                out.append("\u{2009}")
            }
            out.append(character)
        }
        return out
    }

    static func iso(_ date: Date) -> String {
        date.formatted(.iso8601)
    }

    static func firstLines(_ text: String, count: Int) -> String {
        text.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
            .prefix(count)
            .joined(separator: "\n")
    }

    static func joined(_ parts: [String?]) -> String? {
        let kept = parts.compactMap { part -> String? in
            guard let part else { return nil }
            let trimmed = part.trimmingCharacters(in: .whitespacesAndNewlines)
            return trimmed.isEmpty ? nil : trimmed
        }
        return kept.isEmpty ? nil : kept.joined(separator: " · ")
    }
}

struct ModeMoveTarget: Identifiable, Sendable {
    let id = UUID()
    let messageID: String
    let senderLabel: String
    let subjectLabel: String
    let senderRule: Bool
}

@MainActor
@Observable
final class ModeScreenState {
    var hiddenIDs: Set<String> = []
    var tickedIDs: Set<String> = []
    var snoozeRow: MxrDeskRow?
    var scheduleTodo: MxrTodoItem?
    var tuneLine: MxrUpdateLine?
    var moveTarget: ModeMoveTarget?

    func hide(_ id: String) {
        hiddenIDs.insert(id)
    }

    func unhide(_ id: String) {
        hiddenIDs.remove(id)
    }
}

@MainActor
final class ModeSendGate {
    var isCancelled = false
}

@MainActor
struct ModeActions {
    let store: AppStore

    var canTriage: Bool { store.hasCapability("mail_triage") }
    var canSend: Bool { store.hasCapability("mail_send") }

    func toast(_ message: String, glyph: String = "checkmark", undo: (@MainActor @Sendable () async -> Void)? = nil) {
        store.showToast(UndoToastState(message: message, glyphName: glyph, canUndo: undo != nil, onUndo: undo))
    }

    func failed(_ message: String) {
        MXHaptics.shared.failure()
        store.showToast(UndoToastState(message: message, glyphName: "exclamationmark.triangle", canUndo: false))
    }

    func restoreSample() -> @MainActor @Sendable () async -> Void {
        let store = store
        return { store.enterSampleMode() }
    }

    func tomorrowMorning(now: Date = .now) -> (date: Date, label: String) {
        if let preset = store.snoozePresets.first(where: {
            $0.id.lowercased().contains("tomorrow") || $0.name.lowercased().contains("tomorrow")
        }) {
            return (preset.wakeAt, preset.label)
        }
        let calendar = Calendar.current
        let start = calendar.startOfDay(for: now)
        let tomorrow = calendar.date(byAdding: .day, value: 1, to: start) ?? now
        let morning = calendar.date(bySettingHour: 8, minute: 0, second: 0, of: tomorrow) ?? tomorrow
        return (morning, "Tomorrow morning")
    }

    func removeTodoLocally(id: String) {
        if let todos = store.todosData {
            store.todosData = MxrTodoRunwayData(
                generated_at: todos.generated_at,
                header: todos.header,
                headline: todos.headline,
                empty_state: todos.empty_state,
                now: todos.now.filter { $0.id != id },
                coming_up: todos.coming_up.map { week in
                    MxrTodoWeek(week_start: week.week_start, label: week.label, todos: week.todos.filter { $0.id != id })
                },
                later: todos.later.filter { $0.id != id },
                whenever: todos.whenever.filter { $0.id != id },
                done_this_week: todos.done_this_week,
                catchup_count: todos.catchup_count,
                expired_since_last_looked: todos.expired_since_last_looked
            )
        }
        if let now = store.nowData {
            let due = now.due_soon.todos.filter { $0.todo.id != id }
            store.nowData = MxrNowData(
                generated_at: now.generated_at,
                header: now.header,
                headline: now.headline,
                people: now.people,
                due_soon: MxrNowDueData(todos: due, total: UInt32(due.count), more_line: now.due_soon.more_line),
                updates: now.updates,
                reading: now.reading,
                not_now: now.not_now,
                item_count: UInt32(now.people.rows.count + due.count + now.breakthroughs.count),
                empty_state: now.empty_state,
                next_at: now.next_at,
                coming_up: now.coming_up,
                breakthroughs: now.breakthroughs,
                unaccounted: now.unaccounted
            )
        }
    }

    func scheduleTodo(_ todo: MxrTodoItem, at date: Date, label: String) async {
        removeTodoLocally(id: todo.id)
        if store.isSampleMode {
            toast("Scheduled for \(label): \(todo.title)", glyph: "calendar", undo: restoreSample())
            return
        }
        do {
            _ = try await store.api.scheduleTodo(todoID: todo.id, when: ModeText.iso(date))
            store.showToast(UndoToastState(message: "Scheduled for \(label): \(todo.title)", glyphName: "calendar", canUndo: false))
        } catch {
            failed("Could not schedule \(todo.title).")
        }
        await store.refreshAll()
    }

    func notATodo(_ todo: MxrTodoItem) async {
        removeTodoLocally(id: todo.id)
        if store.isSampleMode {
            toast("Not a to do: \(todo.title)", glyph: "checklist", undo: restoreSample())
            return
        }
        do {
            _ = try await store.api.correctTodo(todoID: todo.id, reason: "not_a_todo")
            let store = store
            let todoID = todo.id
            toast("Not a to do: \(todo.title)", glyph: "checklist") {
                _ = try? await store.api.setTodoState(todoIDs: [todoID], action: "undo")
                await store.refreshAll()
            }
        } catch {
            failed("Could not change \(todo.title).")
        }
        await store.refreshAll()
    }

    func reopenTodo(_ todo: MxrTodoItem) async {
        if store.isSampleMode {
            toast("Back to open: \(todo.title)", glyph: "checklist")
            return
        }
        do {
            _ = try await store.api.setTodoState(todoIDs: [todo.id], action: "undo")
            store.showToast(UndoToastState(message: "Back to open: \(todo.title)", glyphName: "checklist", canUndo: false))
        } catch {
            failed("Could not reopen \(todo.title).")
        }
        await store.refreshAll()
    }

    func replyLater(messageID: String, label: String) async -> Bool {
        if store.isSampleMode {
            toast("Reply later: \(label)", glyph: MXGlyph.replyLater.systemName, undo: restoreSample())
            return true
        }
        do {
            try await store.api.setReplyLater(messageID: messageID, flag: true)
            let store = store
            toast("Reply later: \(label)", glyph: MXGlyph.replyLater.systemName) {
                try? await store.api.setReplyLater(messageID: messageID, flag: false)
                await store.refreshAll()
            }
            await store.refreshSecondaryModes()
            return true
        } catch {
            failed("Could not set Reply later.")
            return false
        }
    }

    func removeUpdateLinesLocally(where shouldRemove: (MxrUpdateLine) -> Bool) {
        guard let digest = store.updatesData else { return }
        let nextNeeds = digest.needs_a_look.filter { !shouldRemove($0) }
        let nextChanged = digest.changed.filter { !shouldRemove($0) }
        let nextRoutine = digest.routine.filter { !shouldRemove($0) }
        let remainingAll = nextNeeds + nextChanged + nextRoutine
        let nextMsgCount = remainingAll.reduce(UInt32(0)) { $0 + $1.count }
        let nextSrcCount = UInt32(Set(remainingAll.filter { $0.tracker == nil }.map { "\($0.account_id)::\($0.source_key)" }).count)
        store.updatesData = MxrUpdatesDigestData(
            generated_at: digest.generated_at,
            header: digest.header,
            cut: digest.cut,
            headline: digest.headline,
            message_count: nextMsgCount,
            source_count: nextSrcCount,
            needs_a_look: nextNeeds,
            changed: nextChanged,
            routine: nextRoutine,
            since: digest.since,
            hidden_line: digest.hidden_line,
            expired_line: digest.expired_line,
            expired_count: digest.expired_count,
            let_go_line: digest.let_go_line,
            selection_token: digest.selection_token,
            empty_state: digest.empty_state
        )
    }

    func letGoSource(_ line: MxrUpdateLine) async {
        let existingDigest = store.updatesData
        let cut = existingDigest?.cut.at
        let allLines = (existingDigest?.needs_a_look ?? [])
            + (existingDigest?.changed ?? [])
            + (existingDigest?.routine ?? [])
        let matchingSourceLines = allLines.filter {
            $0.source_key == line.source_key && $0.account_id == line.account_id
        }
        let isSplitOrParcel = line.source_key.hasPrefix("parcel:") || matchingSourceLines.count > 1
        let useLineThreadsOnly = isSplitOrParcel && !line.thread_ids.isEmpty
        let removedIDs: Set<String> = useLineThreadsOnly
            ? [line.id]
            : Set(matchingSourceLines.isEmpty ? [line.id] : matchingSourceLines.map(\.id))

        store.pendingRemovedUpdateLineIDs.formUnion(removedIDs)
        removeUpdateLinesLocally { removedIDs.contains($0.id) }
        defer {
            store.pendingRemovedUpdateLineIDs.subtract(removedIDs)
        }

        if store.isSampleMode {
            toast("Done: \(line.source_name)", glyph: MXGlyph.letGo.systemName, undo: restoreSample())
            return
        }
        do {
            if useLineThreadsOnly {
                var lastMutationID: String?
                let uniqueThreads = Array(NSOrderedSet(array: line.thread_ids)) as? [String] ?? line.thread_ids
                for start in stride(from: 0, to: uniqueThreads.count, by: 100) {
                    let end = min(start + 100, uniqueThreads.count)
                    let chunk = Array(uniqueThreads[start..<end])
                    let res = try await store.api.markModeDone(mode: "updates", threadIDs: chunk)
                    if let mid = res.mutation_id { lastMutationID = mid }
                }
                if let mutationID = lastMutationID {
                    let store = store
                    toast("Done: \(line.source_name)", glyph: MXGlyph.letGo.systemName) {
                        _ = try? await store.api.undoMutation(mutationID: mutationID)
                        await store.refreshUpdatesOnly()
                    }
                } else {
                    toast("Done: \(line.source_name)", glyph: MXGlyph.letGo.systemName)
                }
            } else {
                let result = try await letGoSourceWithRetry(
                    accountID: line.account_id,
                    sourceKey: line.source_key,
                    cut: cut
                )
                if let mutationID = result.mutation_id {
                    let store = store
                    toast(result.line.isEmpty ? "Done: \(line.source_name)" : result.line, glyph: MXGlyph.letGo.systemName) {
                        _ = try? await store.api.undoMutation(mutationID: mutationID)
                        await store.refreshUpdatesOnly()
                    }
                } else {
                    toast(result.line.isEmpty ? "Done: \(line.source_name)" : result.line, glyph: MXGlyph.letGo.systemName)
                }
            }
        } catch {
            store.pendingRemovedUpdateLineIDs.subtract(removedIDs)
            failed("Could not clear \(line.source_name).")
            await store.refreshUpdatesOnly()
            return
        }
        store.pendingRemovedUpdateLineIDs.subtract(removedIDs)
        if store.pendingRemovedUpdateLineIDs.isEmpty {
            await store.refreshUpdatesOnly()
        }
    }

    private func letGoSourceWithRetry(
        accountID: String,
        sourceKey: String,
        cut: Date?
    ) async throws -> MxrUpdatesLetGoData {
        var lastError: Error?
        for attempt in 0..<2 {
            do {
                let preview = try await store.api.letGoUpdates(
                    accountID: accountID,
                    sourceKey: sourceKey,
                    cut: attempt == 0 ? cut : nil,
                    selectionToken: nil,
                    dryRun: true
                )
                if preview.message_count == 0 {
                    return preview
                }
                let token = preview.selection_token.isEmpty ? nil : preview.selection_token
                return try await store.api.letGoUpdates(
                    accountID: accountID,
                    sourceKey: sourceKey,
                    cut: preview.cut_at ?? cut,
                    selectionToken: token,
                    dryRun: false
                )
            } catch {
                lastError = error
                let detail = error.localizedDescription.lowercased()
                if attempt == 0 && detail.contains("changed since the preview") {
                    continue
                }
                throw error
            }
        }
        throw lastError ?? MxrAPIError.unreachable("Could not clear update source.")
    }

    func markSeen(_ line: MxrUpdateLine) async {
        guard !line.message_ids.isEmpty || line.seen_revision != nil else { return }
        let wasUnread = line.unread ?? true
        store.setUpdateLineUnreadOptimistically(lineID: line.id, unread: false)
        if store.isSampleMode {
            toast("Marked seen", glyph: MXGlyph.seen.systemName)
            return
        }
        do {
            if let revision = line.seen_revision, !revision.isEmpty {
                try await store.api.markModeRowSeen(
                    accountID: line.account_id,
                    mode: "updates",
                    rowID: line.id,
                    revision: revision
                )
            }
            if !line.message_ids.isEmpty {
                let res = try await store.api.mutateRead(messageIDs: line.message_ids, read: true)
                if let mid = res.result?.mutation_id {
                    let store = store
                    toast("Marked seen", glyph: MXGlyph.seen.systemName) {
                        _ = try? await store.api.undoMutation(mutationID: mid)
                        await store.refreshUpdatesOnly()
                    }
                } else {
                    toast("Marked seen", glyph: MXGlyph.seen.systemName)
                }
            } else {
                toast("Marked seen", glyph: MXGlyph.seen.systemName)
            }
        } catch {
            store.setUpdateLineUnreadOptimistically(lineID: line.id, unread: wasUnread)
            failed("Could not mark \(line.source_name) seen.")
        }
    }

    func tune(_ line: MxrUpdateLine, setting: String, label: String) async {
        if store.isSampleMode {
            toast("\(line.source_name): \(label)", glyph: MXGlyph.tune.systemName)
            return
        }
        do {
            try await store.api.tuneUpdateSource(accountID: line.account_id, source: line.source_key, setting: setting)
            toast("\(line.source_name): \(label)", glyph: MXGlyph.tune.systemName)
            await store.refreshSecondaryModes()
        } catch {
            failed("Could not tune \(line.source_name).")
        }
    }

    func copyCode(_ code: MxrOneTimeCode) -> Bool {
        guard let deadline = code.copyDeadline(at: .now) else { return false }
        let compact = code.code.filter { !$0.isWhitespace }
        UIPasteboard.general.setItems(
            [[UIPasteboard.typeAutomatic: compact]],
            options: [.localOnly: true, .expirationDate: deadline]
        )
        MXHaptics.shared.codeCopied()
        return true
    }
}

struct ModeRootToolbar<Items: View>: ToolbarContent {
    let onManageAccounts: (() -> Void)?
    let items: Items

    init(onManageAccounts: (() -> Void)?, @ViewBuilder items: () -> Items) {
        self.onManageAccounts = onManageAccounts
        self.items = items()
    }

    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) {
            if let onManageAccounts {
                AccountMenuButton(onManageAccounts: onManageAccounts)
            }
        }
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                items
            } label: {
                MXIcon(.more, size: .toolbar)
                    .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Page menu")
        }
    }
}

struct ModeRootHeader: View {
    let title: String
    let detail: String?
    let accent: Color?

    @Environment(AppStore.self) private var store

    init(_ title: String, detail: String? = nil, accent: Color? = nil) {
        self.title = title
        self.detail = detail
        self.accent = accent
    }

    var body: some View {
        MXRootPageHeader(
            title: title,
            freshness: store.freshnessState,
            detail: detail,
            accent: accent,
            onTapFreshness: { store.showSyncSheet = true },
            onRetry: { Task { await store.triggerServerSync() } }
        )
    }
}

extension MxrOneTimeCode {
    func copyDeadline(at now: Date) -> Date? {
        guard current, now < expires_at, code.contains(where: { !$0.isWhitespace }) else { return nil }
        return min(expires_at, now.addingTimeInterval(180))
    }
}

struct ModeCodeBanners: View {
    let codes: [MxrOneTimeCode]

    var body: some View {
        let now = Date.now
        let active = codes.filter { $0.copyDeadline(at: now) != nil }
        if !active.isEmpty {
            TimelineView(.explicit([now] + active.map(\.expires_at).sorted())) { context in
                let visible = active.filter { $0.copyDeadline(at: max(context.date, .now)) != nil }
                if !visible.isEmpty {
                    HomeCard {
                        ForEach(visible) { code in
                            if code.id != visible.first?.id { MXHairline() }
                            ModeCodeView(code: code)
                        }
                    }
                    .padding(.top, MXSpace.s)
                }
            }
        }
    }
}

private struct ModeCodeView: View {
    let code: MxrOneTimeCode

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.mxReducesMotion) private var reduceMotion
    @State private var copied = false

    private var sender: String {
        code.sender_name.isEmpty ? code.sender_host : code.sender_name
    }

    var body: some View {
        TimelineView(.periodic(from: .now, by: 30)) { context in
            let minutes = max(1, Int(ceil(code.expires_at.timeIntervalSince(context.date) / 60)))
            Button {
                copied = ModeActions(store: store).copyCode(code)
            } label: {
                HStack(spacing: MXSpace.m) {
                    if !typeSize.isAccessibilitySize {
                        clock(at: context.date)
                    }
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: MXSpace.s) {
                            source(minutes: minutes).fixedSize(horizontal: true, vertical: false)
                            Spacer(minLength: 0)
                            digits.fixedSize()
                        }
                        VStack(alignment: .leading, spacing: MXSpace.xs) {
                            source(minutes: minutes)
                            digits
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    MXIcon(copied ? .check : .copy, size: .row)
                        .foregroundStyle(theme.signal)
                        .contentTransition(reduceMotion ? .identity : .symbolEffect(.replace))
                }
                .padding(.horizontal, MXSpace.l)
                .padding(.vertical, MXSpace.m)
                .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.mxRow)
            .accessibilityLabel(copied ? "Copied" : "Copy \(sender) code")
            .accessibilityValue("\(code.code.map(String.init).joined(separator: " ")). Expires in \(minutes) \(minutes == 1 ? "minute" : "minutes")")
            .accessibilityIdentifier("mail.copyCode")
        }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { copied = false }
        }
    }

    private func clock(at now: Date) -> some View {
        let duration = max(1, code.expires_at.timeIntervalSince(code.received_at))
        let remaining = min(1, max(0, code.expires_at.timeIntervalSince(now) / duration))
        return ZStack {
            Circle().stroke(theme.ruleStrong, lineWidth: MXSize.progressLine)
            Circle()
                .trim(from: 0, to: remaining)
                .stroke(theme.signal, style: StrokeStyle(lineWidth: MXSize.progressLine, lineCap: .round))
                .rotationEffect(.degrees(-90))
            MXIcon(.trackersBlocked, size: .row)
                .foregroundStyle(theme.signal)
        }
        .frame(width: MXSize.modeTile, height: MXSize.modeTile)
        .accessibilityHidden(true)
    }

    private func source(minutes: Int) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xxs) {
            Text(sender)
                .mxFont(.bodyStrong)
                .foregroundStyle(theme.text1)
                .lineLimit(2)
            Text(copied ? "Copied" : "Sign-in code · \(minutes)m left")
                .mxFont(.meta)
                .foregroundStyle(copied ? theme.signal : theme.text2)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var digits: some View {
        Text(ModeText.spacedCode(code.code))
            .mxFont(.heading, mono: true)
            .monospacedDigit()
            .foregroundStyle(theme.text1)
            .fixedSize(horizontal: false, vertical: true)
    }
}

enum ModeTodoDue {
    static func label(_ todo: MxrTodoItem, now: Date = .now) -> (text: String, tone: MXTone) {
        let target = todo.act_by_at ?? todo.due_at
        let fallback = target.map { MXDate.compact($0, now: now) } ?? ""
        let trimmed = todo.when_label.trimmingCharacters(in: .whitespacesAndNewlines)
        let raw = trimmed.isEmpty ? fallback : trimmed
        if raw.caseInsensitiveCompare("no date") == .orderedSame {
            return ("", .secondary)
        }
        if todo.overdue { return (raw, .danger) }
        if todo.isDueToday { return (raw, .cue) }
        return (raw, .secondary)
    }

    static func secondary(_ todo: MxrTodoItem) -> String? {
        let fromYou = todo.origin == "manual" || todo.origin == "you"
        let who = fromYou ? nil : (todo.person_label ?? todo.counterparty)
        let when = todo.source_date.map { "from \(MXDate.compact($0))" }
        if fromYou {
            return ModeText.joined(["from you", todo.next])
        }
        return ModeText.joined([who, when])
    }

    static func primary(_ todo: MxrTodoItem) -> String {
        if let amount = todo.amount {
            return "\(todo.title) · \(amount.display)"
        }
        return todo.title
    }

    static func sortKey(_ todo: MxrTodoItem) -> Date {
        todo.act_by_at ?? todo.due_at ?? todo.scheduled_for ?? .distantFuture
    }
}

struct ModeTodoRow: View {
    let todo: MxrTodoItem
    let isChecked: Bool
    let onToggle: () -> Void

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxDensity) private var density

    var body: some View {
        let due = ModeTodoDue.label(todo)
        let secondary = ModeTodoDue.secondary(todo)
        let showAccount = store.isMixingAccounts

        HStack(alignment: .top, spacing: MXSpace.leadGap) {
            MXCheckbox(
                isChecked: isChecked,
                isOverdue: todo.overdue,
                label: isChecked ? "Reopen \(todo.title)" : "Done: \(todo.title)",
                action: onToggle
            )
            .frame(width: MXSpace.leadW, alignment: .center)
            .padding(.top, -10)

            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text(ModeTodoDue.primary(todo))
                    .mxFont(isChecked ? .body : .bodyStrong)
                    .foregroundStyle(isChecked ? theme.text2 : theme.text1)
                    .lineLimit(3)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)

                if !due.text.isEmpty {
                    Text(due.text)
                        .mxFont(.meta)
                        .foregroundStyle(due.tone.color(in: theme))
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                }

                if showAccount || secondary != nil {
                    HStack(alignment: .firstTextBaseline, spacing: MXSpace.xs) {
                        if showAccount {
                            MXAccountMark(
                                tag: store.accountTag(for: todo.account_id),
                                slot: store.accountSlot(for: todo.account_id)
                            )
                        }
                        if let secondary {
                            Text(secondary)
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                                .lineLimit(2)
                                .multilineTextAlignment(.leading)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            .accessibilityLabel(accessibilityText(due: due.text))
        }
        .padding(.horizontal, MXSpace.rowX)
        .padding(.vertical, MXSpace.m)
        .frame(maxWidth: .infinity, minHeight: density.twoLineHeight, alignment: .leading)
        .contentShape(Rectangle())
    }

    private func accessibilityText(due: String) -> String {
        var parts = [todo.title]
        if todo.overdue { parts.append("Overdue") }
        if let amount = todo.amount { parts.append(amount.display) }
        if let secondary = ModeTodoDue.secondary(todo) { parts.append(secondary) }
        if !due.isEmpty { parts.append(due) }
        return parts.joined(separator: ". ")
    }
}

@MainActor
enum ModeTodoSwipes {
    static func edges(
        for todo: MxrTodoItem,
        actions: ModeActions,
        state: ModeScreenState
    ) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        guard actions.canTriage else { return (nil, nil) }
        let store = actions.store
        let morning = actions.tomorrowMorning()
        let done = MXSwipeAction(id: "done", title: "Done", glyph: .check, tone: .signal) {
            Task { await store.completeTodo(todo) }
        }
        let tomorrow = MXSwipeAction(id: "tomorrow", title: "Tomorrow morning", glyph: .snooze, tone: .cue) {
            Task { await actions.scheduleTodo(todo, at: morning.date, label: morning.label) }
        }
        let schedule = MXSwipeAction(id: "schedule", title: "Schedule", glyph: .calendar, tone: .cue, opensSheet: true) {
            state.scheduleTodo = todo
        }
        let notATodo = MXSwipeAction(id: "not-a-todo", title: "Not a to do", glyph: .close, tone: .neutral) {
            Task { await actions.notATodo(todo) }
        }
        return (
            MXSwipeEdge(short: done, long: tomorrow),
            MXSwipeEdge(short: schedule, long: notATodo)
        )
    }
}

extension ModeActions: Sendable {}
