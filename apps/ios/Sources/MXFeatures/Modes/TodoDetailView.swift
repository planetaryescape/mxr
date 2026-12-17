import SwiftUI
import UIKit

public struct TodoDetailView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    private let todoID: String
    private let onNavigate: (AppRoute) -> Void

    @State private var sourcePreview: String?
    @State private var showsSchedule = false
    @State private var moveTarget: ModeMoveTarget?
    @State private var isTicked = false
    @State private var showsEdit = false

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
                    .padding(.bottom, 120)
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
        .navigationTitle(todo?.title ?? "To do")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar { bottomBar }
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
        VStack(alignment: .leading, spacing: MXSpace.l) {
            VStack(alignment: .leading, spacing: MXSpace.s) {
                Text(todo.title)
                    .mxFont(.display)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
                if let when = whenLine(todo) {
                    Text(when)
                        .mxFont(.meta)
                        .foregroundStyle(todo.overdue ? theme.danger : (todo.isDueToday ? theme.cue : theme.text2))
                }
                if let who = todo.person_label ?? todo.counterparty, !who.isEmpty {
                    Text("From \(who)")
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                }
            }

            if let amount = todo.amount {
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    Text("Amount")
                        .mxFont(.eyebrow)
                        .foregroundStyle(theme.text3)
                    Text(amount.display)
                        .mxFont(.heading, mono: true)
                        .foregroundStyle(theme.text1)
                        .textSelection(.enabled)
                }
            }

            let fields = todo.fields.filter { ($0.evidence ?? "").isEmpty == false }
            if !fields.isEmpty {
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    ForEach(Array(fields.enumerated()), id: \.offset) { _, field in
                        VStack(alignment: .leading, spacing: MXSpace.xxs) {
                            Text(field.field.replacingOccurrences(of: "_", with: " "))
                                .mxFont(.eyebrow)
                                .foregroundStyle(theme.text3)
                            Text(field.evidence ?? "")
                                .mxFont(.body)
                                .foregroundStyle(theme.text1)
                                .textSelection(.enabled)
                            if !field.source_label.isEmpty {
                                Text(field.source_label)
                                    .mxFont(.meta)
                                    .foregroundStyle(theme.text3)
                            }
                        }
                    }
                }
            }

            if let threadID = todo.thread_id {
                MXHairline()
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    Text("Source email")
                        .mxFont(.eyebrow)
                        .foregroundStyle(theme.text3)
                    if let sourcePreview, !sourcePreview.isEmpty {
                        Text(sourcePreview)
                            .mxFont(.reading)
                            .foregroundStyle(theme.text2)
                            .lineLimit(3)
                    }
                    if let date = todo.source_date {
                        Text(MXDate.received(date))
                            .mxFont(.meta)
                            .foregroundStyle(theme.text3)
                    }
                    MXQuietButton("Open email", glyph: .inbox) {
                        onNavigate(.thread(threadID: threadID))
                    }
                    .padding(.leading, -MXSpace.s)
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
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.readerTop)
    }

    private func moveAction(_ todo: MxrTodoItem, senderRule: Bool) -> (() -> Void)? {
        guard actions.canTriage, let messageID = todo.source_message_id else { return nil }
        let sender = todo.person_label ?? todo.counterparty ?? "this sender"
        return {
            moveTarget = ModeMoveTarget(messageID: messageID, senderLabel: sender, subjectLabel: todo.title, senderRule: senderRule)
        }
    }

    private func whenLine(_ todo: MxrTodoItem) -> String? {
        if let actBy = todo.act_by_at {
            return "Act by \(MXDate.long(actBy))"
        }
        if let due = todo.due_at {
            return "Due \(MXDate.long(due))"
        }
        if let scheduled = todo.scheduled_for {
            return "Comes back \(MXDate.long(scheduled))"
        }
        if let words = todo.due_words, !words.isEmpty {
            return words
        }
        return todo.when_label.isEmpty ? nil : todo.when_label
    }

    @ToolbarContentBuilder
    private var bottomBar: some ToolbarContent {
        ToolbarItemGroup(placement: .bottomBar) {
            if let todo, actions.canTriage {
                if isDone {
                    Button {
                        let actions = self.actions
                        Task { await actions.reopenTodo(todo) }
                    } label: {
                        Label("Reopen", systemImage: MXGlyph.undo.systemName)
                            .labelStyle(.titleAndIcon)
                    }
                } else {
                    Button {
                        complete(todo)
                    } label: {
                        Label("Done", systemImage: MXGlyph.check.systemName)
                            .labelStyle(.titleAndIcon)
                            .foregroundStyle(theme.signal)
                    }
                    Spacer()
                    Button {
                        showsSchedule = true
                    } label: {
                        Label("Schedule", systemImage: MXGlyph.calendar.systemName)
                            .labelStyle(.titleAndIcon)
                    }
                }
                Spacer()
            }
            if let todo {
                Menu {
                    if actions.canTriage && !isDone {
                        Button {
                            showsEdit = true
                        } label: {
                            Label("Edit", systemImage: MXGlyph.edit.systemName)
                        }
                        Button {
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
        let body = thread.bodies.first { $0.message_id == messageID }?.text_plain
            ?? thread.bodies.first?.text_plain
        if let body, !body.isEmpty {
            sourcePreview = ModeText.firstLines(body, count: 3)
            return
        }
        let row = thread.messages.first { $0.id == messageID } ?? thread.messages.first
        sourcePreview = row?.snippet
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
            .navigationTitle("Edit to do")
            .navigationBarTitleDisplayMode(.inline)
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
