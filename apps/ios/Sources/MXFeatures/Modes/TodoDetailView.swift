import SwiftUI
import UIKit

public struct TodoDetailFact: Identifiable, Sendable, Equatable {
    public let id: String
    public let label: String
    public let value: String
    public let isMono: Bool
    public let tone: Tone

    public enum Tone: Sendable, Equatable {
        case primary
        case danger
        case cue
    }

    public init(id: String, label: String, value: String, isMono: Bool = false, tone: Tone = .primary) {
        self.id = id
        self.label = label
        self.value = value
        self.isMono = isMono
        self.tone = tone
    }
}

public enum TodoDetailFormat: Sendable {
    private static let fieldOrder: [String] = [
        "act_by_at", "due_at", "amount", "counterparty", "surface_at",
        "relevant_until", "event_start", "action_url", "title", "kind"
    ]

    public nonisolated static func fieldLabel(_ raw: String) -> String {
        switch raw {
        case "title": "What"
        case "kind": "Kind"
        case "counterparty": "Who"
        case "amount": "Amount"
        case "due_at": "Due"
        case "act_by_at": "Act by"
        case "surface_at": "Shows up"
        case "relevant_until": "Lets go"
        case "action_url": "Link"
        case "event_start": "Event"
        default:
            raw.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }

    public nonisolated static func orderedProvenance(_ fields: [MxrTodoField]) -> [MxrTodoField] {
        fields
            .filter { field in
                !field.field.hasPrefix("asks_")
                    && (!(field.evidence ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        || !field.source_label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .sorted { lhs, rhs in
                let leftRank = fieldOrder.firstIndex(of: lhs.field) ?? fieldOrder.count
                let rightRank = fieldOrder.firstIndex(of: rhs.field) ?? fieldOrder.count
                if leftRank != rightRank { return leftRank < rightRank }
                return lhs.field < rhs.field
            }
    }

    public nonisolated static func whenFact(
        _ todo: MxrTodoItem,
        now: Date = .now,
        calendar: Calendar = .current,
        locale: Locale = .current
    ) -> TodoDetailFact? {
        let tone: TodoDetailFact.Tone = todo.overdue ? .danger : (todo.isDueToday ? .cue : .primary)
        if let actBy = todo.act_by_at {
            return TodoDetailFact(
                id: "when",
                label: "Act by",
                value: formatDate(actBy, now: now, calendar: calendar, locale: locale),
                tone: tone
            )
        }
        if let due = todo.due_at {
            return TodoDetailFact(
                id: "when",
                label: "Due",
                value: formatDate(due, now: now, calendar: calendar, locale: locale),
                tone: tone
            )
        }
        if let scheduled = todo.scheduled_for {
            return TodoDetailFact(
                id: "when",
                label: "Comes back",
                value: formatDate(scheduled, now: now, calendar: calendar, locale: locale, omitDateOnlySentinel: false),
                tone: .primary
            )
        }
        if let words = todo.due_words?.trimmingCharacters(in: .whitespacesAndNewlines), !words.isEmpty {
            return TodoDetailFact(id: "when", label: "When", value: words, tone: tone)
        }
        let rawLabel = todo.when_label.trimmingCharacters(in: .whitespacesAndNewlines)
        if !rawLabel.isEmpty && rawLabel.caseInsensitiveCompare("no date") != .orderedSame {
            return TodoDetailFact(id: "when", label: "When", value: rawLabel, tone: tone)
        }
        return nil
    }

    public nonisolated static func formatDate(
        _ date: Date,
        now: Date = .now,
        calendar: Calendar = .current,
        locale: Locale = .current,
        omitDateOnlySentinel: Bool = true
    ) -> String {
        let isDateOnlySentinel: Bool
        if omitDateOnlySentinel {
            let localComponents = calendar.dateComponents([.hour, .minute], from: date)
            var utcCalendar = Calendar(identifier: .gregorian)
            utcCalendar.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
            let utcComponents = utcCalendar.dateComponents([.hour, .minute], from: date)
            isDateOnlySentinel =
                ((localComponents.hour == 12 || localComponents.hour == 0) && localComponents.minute == 0)
                || ((utcComponents.hour == 12 || utcComponents.hour == 0) && utcComponents.minute == 0)
        } else {
            isDateOnlySentinel = false
        }

        let sameYear = calendar.component(.year, from: date) == calendar.component(.year, from: now)
        var style = Date.FormatStyle(date: .omitted, time: .omitted, locale: locale, calendar: calendar, timeZone: calendar.timeZone)
            .weekday(.abbreviated)
            .day()
            .month(.abbreviated)
        if !sameYear {
            style = style.year(.defaultDigits)
        }
        if !isDateOnlySentinel {
            style = style.hour(.defaultDigits(amPM: .abbreviated)).minute(.twoDigits)
        }
        return date.formatted(style)
    }

    public nonisolated static func decodeHTMLEntities(_ raw: String) -> String {
        guard raw.contains("&") else { return raw }
        let pattern = "&(#x[0-9A-Fa-f]+|#[0-9]+|[A-Za-z]+);"
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return raw }
        let ns = raw as NSString
        let matches = regex.matches(in: raw, range: NSRange(location: 0, length: ns.length))
        guard !matches.isEmpty else { return raw }

        var output = ""
        var cursor = 0
        for match in matches {
            let range = match.range
            if range.location > cursor {
                output += ns.substring(with: NSRange(location: cursor, length: range.location - cursor))
            }
            let token = ns.substring(with: match.range(at: 1))
            output += resolveEntity(token) ?? ns.substring(with: range)
            cursor = range.location + range.length
        }
        if cursor < ns.length {
            output += ns.substring(from: cursor)
        }
        return output
    }

    private nonisolated static func resolveEntity(_ token: String) -> String? {
        if token.hasPrefix("#x") || token.hasPrefix("#X") {
            guard let code = UInt32(token.dropFirst(2), radix: 16), let scalar = UnicodeScalar(code) else {
                return nil
            }
            return String(scalar)
        }
        if token.hasPrefix("#") {
            guard let code = UInt32(token.dropFirst(1), radix: 10), let scalar = UnicodeScalar(code) else {
                return nil
            }
            return String(scalar)
        }
        switch token {
        case "amp": return "&"
        case "lt": return "<"
        case "gt": return ">"
        case "quot": return "\""
        case "apos": return "'"
        case "nbsp": return " "
        case "ndash": return "-"
        case "hellip": return "..."
        case "rsquo", "lsquo": return "'"
        case "rdquo", "ldquo": return "\""
        default: return nil
        }
    }
}

public struct TodoDetailView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    private let todoID: String
    private let onNavigate: (AppRoute) -> Void

    @State private var sourceSender: String?
    @State private var sourceSubject: String?
    @State private var sourcePreview: String?
    @State private var showsSchedule = false
    @State private var moveTarget: ModeMoveTarget?
    @State private var isTicked = false
    @State private var showsEdit = false
    @State private var showsProvenance = false

    public init(todoID: String, onNavigate: @escaping (AppRoute) -> Void) {
        self.todoID = todoID
        self.onNavigate = onNavigate
    }

    private var actions: ModeActions { ModeActions(store: store) }

    private var todo: MxrTodoItem? {
        if let runway = store.todosData {
            let all = runway.now + runway.coming_up.flatMap(\.todos) + runway.later + runway.whenever + runway.done_this_week
            if let match = all.first(where: { $0.id == todoID }) { return match }
        }
        return store.nowData?.due_soon.todos.first(where: { $0.todo.id == todoID })?.todo
    }

    private var isDone: Bool {
        isTicked || todo?.state == "done"
    }

    public var body: some View {
        ScrollView {
            if let todo {
                content(todo)
                    .padding(.bottom, 96)
            } else {
                MXErrorState(
                    title: "This to do is no longer here.",
                    stillWorks: "It may be done or moved. To do still has the rest.",
                    fixTitle: "Back to To do",
                    onFix: { dismiss() }
                )
            }
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle("To do")
        .toolbar { topMenu }
        .task(id: todo?.thread_id) { await loadSource() }
        .sheet(isPresented: $showsSchedule) {
            if let todo {
                let actions = self.actions
                SnoozeScheduleSheet { date, label in
                    Task { await actions.scheduleTodo(todo, at: date, label: label) }
                    dismiss()
                }
            }
        }
        .sheet(item: $moveTarget) { target in
            MoveToModeSheet(
                messageID: target.messageID,
                senderLabel: target.senderLabel,
                subjectLabel: target.subjectLabel,
                initialSenderRule: target.senderRule
            )
        }
        .sheet(isPresented: $showsEdit) {
            if let todo {
                TodoEditSheet(todo: todo)
            }
        }
    }

    private func content(_ todo: MxrTodoItem) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xl) {
            heroSection(todo)

            if actions.canTriage {
                actionSection(todo)
            }

            if let threadID = todo.thread_id {
                sourceEmailSection(todo, threadID: threadID)
            }

            footerSection(todo)
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.readerTop)
    }

    private func heroSection(_ todo: MxrTodoItem) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            if let badge = statusBadge(todo) {
                Text(badge.label)
                    .mxFont(.eyebrow)
                    .foregroundStyle(badge.color)
                    .padding(.horizontal, MXSpace.s)
                    .padding(.vertical, MXSpace.xs)
                    .background(theme.inkFill, in: Capsule())
            }

            Text(todo.title)
                .mxFont(.display)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)

            let facts = summaryFacts(todo)
            if !facts.isEmpty {
                factsCard(facts)
            }
        }
    }

    private func statusBadge(_ todo: MxrTodoItem) -> (label: String, color: Color)? {
        if isDone { return ("DONE", theme.ok) }
        if todo.overdue { return ("OVERDUE", theme.danger) }
        if todo.isDueToday { return ("DUE TODAY", theme.cue) }
        if todo.scheduled_for != nil { return ("SCHEDULED", theme.text2) }
        return nil
    }

    private func summaryFacts(_ todo: MxrTodoItem) -> [TodoDetailFact] {
        var facts: [TodoDetailFact] = []
        if let when = TodoDetailFormat.whenFact(todo) {
            facts.append(when)
        }
        if let who = (todo.person_label ?? todo.counterparty)?.trimmingCharacters(in: .whitespacesAndNewlines), !who.isEmpty {
            facts.append(TodoDetailFact(id: "from", label: "From", value: who))
        }
        if let amount = todo.amount {
            facts.append(TodoDetailFact(id: "amount", label: "Amount", value: amount.display, isMono: true))
        }
        if let next = todo.next?.trimmingCharacters(in: .whitespacesAndNewlines), !next.isEmpty {
            facts.append(TodoDetailFact(id: "next", label: "Next", value: next))
        }
        return facts
    }

    private func factsCard(_ facts: [TodoDetailFact]) -> some View {
        VStack(spacing: 0) {
            ForEach(Array(facts.enumerated()), id: \.element.id) { index, fact in
                HStack(alignment: .firstTextBaseline, spacing: MXSpace.m) {
                    Text(fact.label)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .frame(minWidth: 72, alignment: .leading)
                    Text(fact.value)
                        .mxFont(.body, mono: fact.isMono)
                        .foregroundStyle(factColor(fact.tone))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
                .padding(.horizontal, MXSpace.m)
                .padding(.vertical, MXSpace.m)
                if index < facts.count - 1 {
                    MXHairline()
                        .padding(.leading, MXSpace.m)
                }
            }
        }
        .background(theme.inkLamp)
        .clipShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                .strokeBorder(theme.ruleSoft, lineWidth: 1)
        )
    }

    private func factColor(_ tone: TodoDetailFact.Tone) -> Color {
        switch tone {
        case .primary: theme.text1
        case .danger: theme.danger
        case .cue: theme.cue
        }
    }

    private func actionSection(_ todo: MxrTodoItem) -> some View {
        VStack(spacing: MXSpace.s) {
            if isDone {
                MXSecondaryButton("Reopen", glyph: .undo, fullWidth: true) {
                    let actions = self.actions
                    Task { await actions.reopenTodo(todo) }
                }
            } else {
                MXPrimaryButton("Mark done", glyph: .check, fullWidth: true) {
                    complete(todo)
                }
                HStack(spacing: MXSpace.s) {
                    MXSecondaryButton("Schedule", glyph: .calendar, fullWidth: true) {
                        showsSchedule = true
                    }
                    MXSecondaryButton("Edit", glyph: .edit, fullWidth: true) {
                        showsEdit = true
                    }
                }
            }
        }
    }

    private func sourceEmailSection(_ todo: MxrTodoItem, threadID: String) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            Text("Source email")
                .mxFont(.eyebrow)
                .foregroundStyle(theme.text3)

            Button {
                onNavigate(.thread(threadID: threadID))
            } label: {
                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    HStack(alignment: .center, spacing: MXSpace.s) {
                        Text(sourceHeaderLine(todo))
                            .mxFont(.meta)
                            .foregroundStyle(theme.text3)
                            .lineLimit(1)
                        Spacer(minLength: MXSpace.s)
                        MXIcon(.chevronRight, size: .meta)
                            .foregroundStyle(theme.text3)
                    }

                    if let subject = sourceSubject, !subject.isEmpty {
                        Text(subject)
                            .mxFont(.heading)
                            .foregroundStyle(theme.text1)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                    }

                    if let preview = sourcePreview, !preview.isEmpty {
                        Text(preview)
                            .mxFont(.body)
                            .foregroundStyle(theme.text2)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                    }
                }
                .padding(MXSpace.m)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(theme.inkLamp)
                .clipShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                        .strokeBorder(theme.ruleSoft, lineWidth: 1)
                )
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Open source email")
        }
    }

    private func sourceHeaderLine(_ todo: MxrTodoItem) -> String {
        let sender = sourceSender ?? todo.person_label ?? todo.counterparty
        let date = todo.source_date.map { MXDate.received($0) }
        return ModeText.joined([sender, date]) ?? "Open email"
    }

    private func footerSection(_ todo: MxrTodoItem) -> some View {
        let provenance = TodoDetailFormat.orderedProvenance(todo.fields)
        return VStack(alignment: .leading, spacing: MXSpace.m) {
            if !provenance.isEmpty {
                MXHairline()
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    Button {
                        withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                            showsProvenance.toggle()
                        }
                    } label: {
                        HStack(spacing: MXSpace.s) {
                            Text("How mxr worked this out")
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                            Spacer()
                            MXIcon(showsProvenance ? .chevronDown : .chevronRight, size: .meta)
                                .foregroundStyle(theme.text3)
                        }
                        .frame(minHeight: MXHit.min)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)

                    if showsProvenance {
                        VStack(alignment: .leading, spacing: MXSpace.m) {
                            ForEach(Array(provenance.enumerated()), id: \.offset) { _, field in
                                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                                    HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                                        Text(TodoDetailFormat.fieldLabel(field.field))
                                            .mxFont(.meta)
                                            .foregroundStyle(theme.text1)
                                        if !field.source_label.isEmpty {
                                            Text(field.source_label)
                                                .mxFont(.meta)
                                                .foregroundStyle(theme.text3)
                                        }
                                    }
                                    if let evidence = field.evidence?.trimmingCharacters(in: .whitespacesAndNewlines),
                                       !evidence.isEmpty {
                                        Text(TodoDetailFormat.decodeHTMLEntities(evidence))
                                            .mxFont(.meta)
                                            .foregroundStyle(theme.text2)
                                            .fixedSize(horizontal: false, vertical: true)
                                            .textSelection(.enabled)
                                    }
                                }
                            }
                        }
                        .padding(MXSpace.m)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(theme.inkFill)
                        .clipShape(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
                    }
                }
            }

            MXHairline()
            MXWhyHereLine(
                modeGlyph: .todo,
                reason: ModeText.reason(todo.why).isEmpty ? "an email asked you to do this" : ModeText.reason(todo.why),
                status: todo.origin == "manual" ? "You chose" : nil,
                onMoveEmail: moveAction(todo, senderRule: false),
                onMoveSender: moveAction(todo, senderRule: true)
            )
        }
    }

    private func moveAction(_ todo: MxrTodoItem, senderRule: Bool) -> (() -> Void)? {
        guard actions.canTriage, let messageID = todo.source_message_id else { return nil }
        let sender = todo.person_label ?? todo.counterparty ?? "this sender"
        return {
            moveTarget = ModeMoveTarget(messageID: messageID, senderLabel: sender, subjectLabel: todo.title, senderRule: senderRule)
        }
    }

    @ToolbarContentBuilder
    private var topMenu: some ToolbarContent {
        if let todo {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    if actions.canTriage && !isDone {
                        Button {
                            showsEdit = true
                        } label: {
                            Label("Edit", systemImage: MXGlyph.edit.systemName)
                        }
                        Button {
                            showsSchedule = true
                        } label: {
                            Label("Schedule", systemImage: MXGlyph.calendar.systemName)
                        }
                        Button(role: .destructive) {
                            let actions = self.actions
                            Task { await actions.notATodo(todo) }
                            dismiss()
                        } label: {
                            Label("Not a to do", systemImage: MXGlyph.close.systemName)
                        }
                    }
                    if let threadID = todo.thread_id {
                        Button {
                            onNavigate(.thread(threadID: threadID))
                        } label: {
                            Label("Open email", systemImage: MXGlyph.inbox.systemName)
                        }
                    }
                    Button {
                        UIPasteboard.general.string = todo.title
                        MXHaptics.shared.codeCopied()
                    } label: {
                        Label("Copy", systemImage: MXGlyph.copy.systemName)
                    }
                } label: {
                    MXIcon(.more, size: .toolbar)
                }
                .accessibilityLabel("More")
            }
        }
    }

    private func complete(_ todo: MxrTodoItem) {
        MXHaptics.shared.todoTick()
        isTicked = true
        let store = self.store
        Task { await store.completeTodo(todo) }
        dismiss()
    }

    private func loadSource() async {
        guard let todo, let threadID = todo.thread_id else { return }
        guard let thread = await store.loadThread(threadID: threadID) else { return }
        let messageID = todo.source_message_id
        let row = thread.messages.first { $0.id == messageID } ?? thread.messages.first
        if let row {
            let sender = TodoDetailFormat.decodeHTMLEntities(row.sender).trimmingCharacters(in: .whitespacesAndNewlines)
            if !sender.isEmpty { sourceSender = sender }
            let subject = TodoDetailFormat.decodeHTMLEntities(row.subject).trimmingCharacters(in: .whitespacesAndNewlines)
            if !subject.isEmpty { sourceSubject = subject }
        }
        let body = row.flatMap { matched in
            thread.bodies.first { $0.message_id == matched.id }?.text_plain
        }
        if let body, !body.isEmpty {
            sourcePreview = TodoDetailFormat.decodeHTMLEntities(ModeText.firstLines(body, count: 2))
            return
        }
        if let snippet = row?.snippet, !snippet.isEmpty {
            sourcePreview = TodoDetailFormat.decodeHTMLEntities(snippet)
        }
    }
}

private struct TodoEditSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    private let todoID: String
    private let originalTitle: String
    private let originalDue: Date?

    @State private var title: String
    @State private var hasDue: Bool
    @State private var due: Date
    @State private var isSaving = false
    @State private var titleError: String?

    init(todo: MxrTodoItem) {
        self.todoID = todo.id
        self.originalTitle = todo.title
        self.originalDue = todo.due_at
        _title = State(initialValue: todo.title)
        _hasDue = State(initialValue: todo.due_at != nil)
        _due = State(initialValue: todo.due_at ?? Calendar.current.date(byAdding: .day, value: 1, to: Date()) ?? Date())
    }

    private var trimmedTitle: String {
        title.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var titleChanged: Bool {
        trimmedTitle != originalTitle
    }

    private var dueChanged: Bool {
        switch (originalDue, hasDue) {
        case (nil, false): return false
        case (nil, true), (.some, false): return true
        case (.some(let original), true):
            return !Calendar.current.isDate(original, inSameDayAs: due)
        }
    }

    private var canSave: Bool {
        !isSaving && !trimmedTitle.isEmpty && (titleChanged || dueChanged)
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.l) {
                    VStack(alignment: .leading, spacing: MXSpace.xs) {
                        Text("Title")
                            .mxFont(.eyebrow)
                            .foregroundStyle(theme.text3)
                        TextField("What needs doing", text: $title, axis: .vertical)
                            .lineLimit(1...3)
                            .mxFont(.heading)
                            .foregroundStyle(theme.text1)
                            .padding(.horizontal, MXSpace.m)
                            .padding(.vertical, MXSpace.s)
                            .frame(minHeight: MXHit.min)
                            .background(theme.inkFill)
                            .overlay(
                                RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                                    .strokeBorder(titleError == nil ? theme.inputBorder : theme.danger, lineWidth: 1)
                            )
                            .clipShape(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
                            .onChange(of: title) { _, _ in titleError = nil }
                        if let titleError {
                            Text(titleError)
                                .mxFont(.meta)
                                .foregroundStyle(theme.danger)
                        }
                    }

                    MXHairline()

                    VStack(alignment: .leading, spacing: MXSpace.s) {
                        Toggle(isOn: $hasDue.animation(MXMotion.easeOut(duration: MXMotion.fast))) {
                            Text("Due date")
                                .mxFont(.body)
                                .foregroundStyle(theme.text1)
                        }
                        .tint(theme.signal)
                        .frame(minHeight: MXHit.min)
                        if hasDue {
                            DatePicker("Due", selection: $due, displayedComponents: [.date])
                                .datePickerStyle(.graphical)
                                .tint(theme.signal)
                                .labelsHidden()
                        } else {
                            Text("No due date. It stays in To do until you tick it off.")
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                        }
                    }

                    MXPrimaryButton(isSaving ? "Saving" : "Save", fullWidth: true) {
                        Task { await save() }
                    }
                    .disabled(!canSave)
                    .padding(.top, MXSpace.s)
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.l)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(theme.inkOverlay.ignoresSafeArea())
            .mxInlineTitle("Edit to do")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(theme.text2)
                }
            }
        }
        .presentationDetents([.large])
        .presentationBackground(theme.inkOverlay)
        .interactiveDismissDisabled(isSaving)
    }

    private func save() async {
        guard !trimmedTitle.isEmpty else {
            titleError = "A to do needs a title."
            return
        }
        guard canSave else { return }
        isSaving = true
        defer { isSaving = false }
        if titleChanged {
            let ok = await store.editTodoField(todoID: todoID, field: "title", value: trimmedTitle)
            guard ok else { return }
        }
        if dueChanged {
            let ok = await store.editTodoField(todoID: todoID, field: "due", value: hasDue ? Self.dueValue(due) : "")
            guard ok else { return }
        }
        dismiss()
    }

    private static func dueValue(_ date: Date) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.timeZone = TimeZone.current
        formatter.dateFormat = "yyyy-MM-dd'T'12:00"
        return formatter.string(from: date)
    }
}
