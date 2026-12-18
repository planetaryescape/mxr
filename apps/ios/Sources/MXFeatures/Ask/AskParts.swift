import SwiftUI

struct AskUserBubble: View {
    @Environment(\.mxTheme) private var theme
    let text: String

    var body: some View {
        HStack {
            Spacer(minLength: MXSpace.xxl)
            Text(text)
                .mxFont(.body)
                .foregroundStyle(theme.text1)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, MXSpace.m)
                .padding(.vertical, MXSpace.s)
                .background(
                    RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                        .fill(theme.signalSoft)
                )
        }
        .padding(.horizontal, MXSpace.pageX)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("You asked: \(text)")
    }
}

struct AskAnswerView: View {
    @Environment(\.mxTheme) private var theme
    let item: MxrAskItem
    let failedTitles: [String]
    let onOpen: (MxrAskLinkTarget) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            if !item.text.isEmpty {
                Text(MxrAskText.markdown(item.text))
                    .mxFont(.reading)
                    .foregroundStyle(theme.text1)
                    .tint(theme.signal)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, MXSpace.pageX)
            }
            if !failedTitles.isEmpty {
                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    Text("These didn't happen, whatever the reply says:")
                        .mxFont(.meta)
                        .foregroundStyle(theme.danger)
                    ForEach(Array(failedTitles.enumerated()), id: \.offset) { _, title in
                        HStack(alignment: .firstTextBaseline, spacing: MXSpace.xs) {
                            MXIcon(.close, size: .meta)
                                .accessibilityHidden(true)
                            Text(title)
                                .mxFont(.meta)
                        }
                        .foregroundStyle(theme.danger)
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
            }
            AskCitedLinks(citations: MxrAskText.citations(in: item.text, excluding: item.rows), onOpen: onOpen)
            if !item.rows.isEmpty {
                AskRowsCard(rows: item.rows, onOpen: onOpen)
            }
        }
    }
}

struct AskRowsCard: View {
    @Environment(\.mxTheme) private var theme
    let rows: [MxrAskReadoutRow]
    let onOpen: (MxrAskLinkTarget) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                AskReadoutRowView(row: row, onOpen: onOpen)
                if index < rows.count - 1 {
                    MXHairline()
                        .padding(.leading, MXSpace.m + 32 + MXSpace.m)
                }
            }
        }
        .background(
            RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous).fill(theme.inkLamp)
        )
        .clipShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
        .padding(.horizontal, MXSpace.pageX)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("The emails and people in this reply")
    }
}

struct AskReadoutRowView: View {
    @Environment(\.mxTheme) private var theme
    let row: MxrAskReadoutRow
    let onOpen: (MxrAskLinkTarget) -> Void

    var body: some View {
        let target = row.link?.target
        Button {
            if let target { onOpen(target) }
        } label: {
            HStack(alignment: .center, spacing: MXSpace.m) {
                MXAvatar(name: row.sender ?? row.detail ?? row.title, size: 32)
                VStack(alignment: .leading, spacing: 2) {
                    Text(row.title.isEmpty ? "(no subject)" : row.title)
                        .mxFont(row.unread ? .bodyStrong : .body)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                    if let secondary = row.secondaryLine {
                        Text(secondary)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: MXSpace.s)
                if row.attachment {
                    MXIcon(.attachment, size: .meta)
                        .foregroundStyle(theme.text3)
                }
                if let date = row.atDate {
                    MXRowTime(MXDate.compact(date))
                }
                if target != nil {
                    MXIcon(.chevronRight, size: .meta)
                        .foregroundStyle(theme.text3)
                        .accessibilityHidden(true)
                }
            }
            .padding(.horizontal, MXSpace.m)
            .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .disabled(target == nil)
        .askLinkPreview(target, title: row.title, onOpen: onOpen)
    }
}

struct AskSummaryRow: View {
    @Environment(\.mxTheme) private var theme
    let text: String

    var body: some View {
        AskDisclosure(title: "Earlier messages summarised") {
            Text(MxrAskText.markdown(text))
                .mxFont(.body)
                .foregroundStyle(theme.text2)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, MXSpace.pageX)
    }
}

struct AskDisclosure<Content: View>: View {
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    let title: String
    @ViewBuilder let content: () -> Content
    @State private var isOpen = false

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            Button {
                withAnimation(reduceMotion ? nil : MXMotion.easeOut(duration: MXMotion.fast)) { isOpen.toggle() }
            } label: {
                HStack(spacing: MXSpace.xs) {
                    MXIcon(isOpen ? .chevronDown : .chevronRight, size: .meta)
                        .accessibilityHidden(true)
                    Text(title)
                        .mxFont(.meta)
                    Spacer(minLength: 0)
                }
                .foregroundStyle(theme.text3)
                .frame(minHeight: MXHit.min)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(isOpen ? "Shown" : "Hidden")
            if isOpen {
                content()
                    .transition(.opacity)
            }
        }
    }
}

struct AskStepsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    let conversationID: String
    let items: [MxrAskItem]
    let onOpen: (MxrAskLinkTarget) -> Void

    @State private var isOpen = false
    @State private var openStepIDs: Set<String> = []
    @State private var undoneIDs: Set<String> = []
    @State private var undoingID: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(reduceMotion ? nil : MXMotion.easeOut(duration: MXMotion.fast)) { isOpen.toggle() }
            } label: {
                HStack(spacing: MXSpace.xs) {
                    MXIcon(isOpen ? .chevronDown : .chevronRight, size: .meta)
                        .accessibilityHidden(true)
                    Text(AskTranscript.foldLine(items))
                        .mxFont(.meta)
                        .lineLimit(2)
                    Spacer(minLength: 0)
                }
                .foregroundStyle(theme.text3)
                .frame(minHeight: MXHit.min)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(isOpen ? "Shown" : "Hidden")
            .accessibilityIdentifier("ask.steps")
            if isOpen {
                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    ForEach(items) { item in
                        stepRow(item)
                    }
                }
                .transition(.opacity)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
    }

    private func stepRow(_ item: MxrAskItem) -> some View {
        let look = AskTranscript.stateGlyph(item.state)
        let expanded = openStepIDs.contains(item.id)
        return VStack(alignment: .leading, spacing: MXSpace.xs) {
            HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                Group {
                    if item.state == "running" {
                        ProgressView().controlSize(.mini)
                    } else {
                        MXIcon(look.glyph, size: .meta)
                            .foregroundStyle(look.tone.color(in: theme))
                    }
                }
                .frame(width: 18)
                .accessibilityLabel(AskTranscript.stateWords(item.state))
                Button {
                    withAnimation(reduceMotion ? nil : MXMotion.easeOut(duration: MXMotion.fast)) {
                        if expanded { openStepIDs.remove(item.id) } else { openStepIDs.insert(item.id) }
                    }
                } label: {
                    Text(item.stepTitle)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                if let mutationID = item.undoMutationID, !undoneIDs.contains(mutationID) {
                    Button {
                        Task { await undo(mutationID) }
                    } label: {
                        Text(undoingID == mutationID ? "Undoing" : "Undo")
                            .mxFont(.control)
                    }
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    .disabled(undoingID != nil)
                    .accessibilityIdentifier("ask.undo.\(item.call_id ?? item.id)")
                }
            }
            .frame(minHeight: 32)
            if expanded {
                stepDetail(item)
                    .padding(.leading, 18 + MXSpace.s)
                    .transition(.opacity)
            }
        }
    }

    @ViewBuilder
    private func stepDetail(_ item: MxrAskItem) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            if let reason = item.reason, !reason.isEmpty, reason != item.stepTitle {
                Text(reason)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let readout = item.readout {
                if let total = readout.total {
                    Text(total == 0 ? "Found nothing" : "Found \(total)")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                }
                ForEach(Array(readout.facts.enumerated()), id: \.offset) { _, fact in
                    HStack(alignment: .firstTextBaseline) {
                        Text(fact.label)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text3)
                        Spacer(minLength: MXSpace.s)
                        Text(fact.value)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text1)
                            .multilineTextAlignment(.trailing)
                    }
                }
                AskReadoutRowsView(
                    rows: readout.rows,
                    total: readout.total,
                    loadRest: loadRest(for: item),
                    onOpen: onOpen
                )
            }
            AskDisclosure(title: "Details") {
                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    Text(item.tool ?? "")
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text2)
                    if let arguments = item.arguments {
                        Text(arguments.prettyPrinted)
                            .mxFont(.meta, mono: true)
                            .foregroundStyle(theme.text3)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let result = item.result, !result.isEmpty {
                        Text(AskStepsView.pretty(result))
                            .mxFont(.meta, mono: true)
                            .foregroundStyle(theme.text3)
                            .textSelection(.enabled)
                            .lineLimit(40)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
    }

    private func loadRest(for item: MxrAskItem) -> (() async throws -> MxrAskStepRows)? {
        guard let callID = item.call_id, !conversationID.isEmpty else { return nil }
        let api = store.api
        let conversationID = conversationID
        let seq = item.seq
        return { try await api.fetchAskStepRows(conversationID: conversationID, callID: callID, seq: seq) }
    }

    static func pretty(_ raw: String) -> String {
        guard let data = raw.data(using: .utf8), let json = try? JSONDecoder().decode(MxrAskJSON.self, from: data) else { return raw }
        let text = json.prettyPrinted
        return text.isEmpty ? raw : text
    }

    private func undo(_ mutationID: String) async {
        undoingID = mutationID
        defer { undoingID = nil }
        do {
            try await store.api.undoMutation(mutationID: mutationID)
            undoneIDs.insert(mutationID)
            store.showToast(UndoToastState(message: "Undone.", glyphName: MXGlyph.undo.systemName, canUndo: false))
            await store.refreshSecondaryModes()
        } catch {
            if store.askForPermission(ifNeededBy: error) { return }
            MXHaptics.shared.failure()
            store.showToast(UndoToastState(
                message: "Could not undo that. Its undo window may have passed.",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }
}

struct AskApprovalCard: View {
    @Environment(\.mxTheme) private var theme
    let pending: MxrAskPending
    let isDeciding: Bool
    let onApply: () -> Void
    let onSendBack: (String?) -> Void

    @State private var showsAllMessages = false
    @State private var showsNote = false
    @State private var note = ""

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text("PROOF")
                    .mxFont(.eyebrow)
                    .foregroundStyle(theme.text3)
                Text(pending.displayTitle)
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
                if !pending.reason.isEmpty {
                    Text(pending.reason)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            preview
            if let warning = pending.displayWarning {
                HStack(alignment: .firstTextBaseline, spacing: MXSpace.xs) {
                    MXIcon(.warning, size: .meta)
                        .accessibilityHidden(true)
                    Text(warning)
                        .mxFont(.meta)
                }
                .foregroundStyle(theme.danger)
            }
            AskDisclosure(title: "The exact change") {
                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    Text(pending.tool ?? "")
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text2)
                    if let arguments = pending.arguments {
                        Text(arguments.prettyPrinted)
                            .mxFont(.meta, mono: true)
                            .foregroundStyle(theme.text3)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            if showsNote {
                TextField("Why, or what to do instead (optional)", text: $note, axis: .vertical)
                    .lineLimit(1...4)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .padding(.horizontal, MXSpace.m)
                    .padding(.vertical, MXSpace.s)
                    .frame(minHeight: MXHit.min)
                    .background(
                        RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous).fill(theme.inkFill)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                            .strokeBorder(theme.inputBorder, lineWidth: 1)
                    )
                    .accessibilityIdentifier("ask.sendBackNote")
            }
            VStack(spacing: MXSpace.s) {
                Button(action: onApply) {
                    HStack(spacing: MXSpace.s) {
                        if isDeciding { ProgressView().tint(theme.onSignal) }
                        Text("Apply")
                    }
                }
                .buttonStyle(.mxPrimaryFullWidth)
                .disabled(isDeciding)
                .accessibilityIdentifier("ask.apply")
                Button {
                    if showsNote {
                        let trimmed = note.trimmingCharacters(in: .whitespacesAndNewlines)
                        onSendBack(trimmed.isEmpty ? nil : trimmed)
                    } else {
                        showsNote = true
                    }
                } label: {
                    Text("Send back")
                }
                .buttonStyle(MXSecondaryButtonStyle(fullWidth: true))
                .disabled(isDeciding)
                .accessibilityHint(showsNote ? "Sends this back with your note" : "Add an optional note, then send it back")
                .accessibilityIdentifier("ask.sendBack")
            }
        }
        .padding(MXSpace.l)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous).fill(theme.inkLamp)
        )
        .padding(.horizontal, MXSpace.pageX)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ask.proof")
    }

    @ViewBuilder
    private var preview: some View {
        switch MxrAskText.previewSummary(preview: pending.preview, previewError: pending.preview_error) {
        case .messages(let messages):
            let visible = showsAllMessages ? messages : Array(messages.prefix(5))
            VStack(alignment: .leading, spacing: 0) {
                ForEach(visible) { message in
                    HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(message.subject)
                                .mxFont(.body)
                                .foregroundStyle(theme.text1)
                                .lineLimit(1)
                            if !message.from.isEmpty {
                                Text(message.from)
                                    .mxFont(.meta)
                                    .foregroundStyle(theme.text2)
                                    .lineLimit(1)
                            }
                        }
                        Spacer(minLength: MXSpace.s)
                        if let raw = message.date, let date = MxrJSON.parseDate(raw) {
                            MXRowTime(MXDate.compact(date))
                        }
                    }
                    .padding(.vertical, MXSpace.xs)
                    .accessibilityElement(children: .combine)
                }
                if messages.count > 5 {
                    Button(showsAllMessages ? "Show fewer" : "and \(messages.count - 5) more") {
                        showsAllMessages.toggle()
                    }
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    .padding(.leading, -MXSpace.s)
                }
            }
        case .draft(let draft):
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text("To \(draft.to.isEmpty ? "(no recipients)" : draft.to)")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                Text(draft.subject.isEmpty ? "(no subject)" : draft.subject)
                    .mxFont(.bodyStrong)
                    .foregroundStyle(theme.text1)
                if !draft.body.isEmpty {
                    Text(draft.body)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .lineLimit(6)
                }
            }
        case .failed(let message):
            Text("The preview failed: \(message)")
                .mxFont(.meta)
                .foregroundStyle(theme.danger)
                .fixedSize(horizontal: false, vertical: true)
        case .empty:
            EmptyView()
        }
    }
}

struct AskQuestionCard: View {
    @Environment(\.mxTheme) private var theme
    let pending: MxrAskPending
    let isDeciding: Bool
    let onAnswer: ([MxrAskAnswer]) -> Void
    let onSkip: () -> Void

    @State private var selections: [Int: Set<String>] = [:]
    @State private var others: [Int: String] = [:]

    private var isComplete: Bool {
        pending.questions.indices.allSatisfy { index in
            !(selections[index] ?? []).isEmpty || !(others[index] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            if !pending.reason.isEmpty {
                Text(pending.reason)
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            ForEach(Array(pending.questions.enumerated()), id: \.offset) { index, question in
                questionView(question, index: index)
            }
            VStack(spacing: MXSpace.s) {
                Button {
                    onAnswer(answers)
                } label: {
                    HStack(spacing: MXSpace.s) {
                        if isDeciding { ProgressView().tint(theme.onSignal) }
                        Text("Answer")
                    }
                }
                .buttonStyle(.mxPrimaryFullWidth)
                .disabled(isDeciding || !isComplete)
                .accessibilityIdentifier("ask.answer")
                Button("Skip", action: onSkip)
                    .buttonStyle(MXQuietButtonStyle(tone: .secondary))
                    .disabled(isDeciding)
                    .accessibilityIdentifier("ask.skip")
            }
        }
        .padding(MXSpace.l)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous).fill(theme.inkLamp)
        )
        .padding(.horizontal, MXSpace.pageX)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ask.question")
    }

    private var answers: [MxrAskAnswer] {
        pending.questions.indices.map { index in
            let ordered = MxrAskText.orderedOptions(pending.questions[index].options).map(\.label)
            let chosen = ordered.filter { (selections[index] ?? []).contains($0) }
            let other = (others[index] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            return MxrAskAnswer(selected: chosen, other: other.isEmpty ? nil : other)
        }
    }

    private func questionView(_ question: MxrAskQuestion, index: Int) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            if let header = question.header, !header.isEmpty {
                Text(header.uppercased())
                    .mxFont(.eyebrow)
                    .foregroundStyle(theme.text3)
            }
            Text(question.question)
                .mxFont(.heading)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
            ForEach(Array(MxrAskText.orderedOptions(question.options).enumerated()), id: \.offset) { optionIndex, option in
                optionRow(option, question: question, index: index, optionIndex: optionIndex)
            }
            if question.allow_other {
                TextField("Something else", text: Binding(
                    get: { others[index] ?? "" },
                    set: { value in
                        others[index] = value
                        if !question.multi_select, !value.isEmpty { selections[index] = [] }
                    }
                ))
                .mxFont(.body)
                .foregroundStyle(theme.text1)
                .padding(.horizontal, MXSpace.m)
                .frame(minHeight: MXHit.min)
                .background(
                    RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous).fill(theme.inkFill)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                        .strokeBorder(theme.inputBorder, lineWidth: 1)
                )
                .accessibilityIdentifier("ask.question.\(index).other")
            }
        }
    }

    private func optionRow(
        _ option: (label: String, description: String?, recommended: Bool),
        question: MxrAskQuestion,
        index: Int,
        optionIndex: Int
    ) -> some View {
        let selected = (selections[index] ?? []).contains(option.label)
        return Button {
            var current = selections[index] ?? []
            if question.multi_select {
                if selected { current.remove(option.label) } else { current.insert(option.label) }
            } else {
                current = selected ? [] : [option.label]
                if !current.isEmpty { others[index] = "" }
            }
            selections[index] = current
        } label: {
            HStack(alignment: .top, spacing: MXSpace.m) {
                MXIcon(selected ? .checkboxChecked : .checkbox, size: .row)
                    .foregroundStyle(selected ? theme.signal : theme.text3)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: MXSpace.s) {
                        Text(option.label)
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                            .multilineTextAlignment(.leading)
                        if option.recommended {
                            Text("recommended")
                                .mxFont(.meta)
                                .foregroundStyle(theme.signal)
                        }
                    }
                    if let description = option.description, !description.isEmpty {
                        Text(description)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .multilineTextAlignment(.leading)
                    }
                }
                Spacer(minLength: 0)
            }
            .frame(minHeight: MXHit.min, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("ask.question.\(index).option.\(optionIndex)")
    }
}

struct AskHistorySheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    let currentID: String?
    let onOpen: (String) -> Void
    let onDeleted: (String) -> Void

    @State private var conversations: [MxrAskConversationSummary]?
    @State private var loadError: String?
    @State private var isLoading = false
    @State private var deleteProof: MxrAskDeleteResult?
    @State private var deletingID: String?
    @State private var permission: MxrPermissionRequired?

    var body: some View {
        NavigationStack {
            List {
                content
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .background(theme.inkOverlay.ignoresSafeArea())
            .mxInlineTitle("Past conversations")
            .refreshable { await load() }
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(theme.signal)
                }
            }
            .confirmationDialog(
                "Delete this conversation?",
                isPresented: Binding(get: { deleteProof != nil }, set: { if !$0 { deleteProof = nil } }),
                titleVisibility: .visible,
                presenting: deleteProof
            ) { proof in
                Button("Delete conversation", role: .destructive) {
                    Task { await delete(proof) }
                }
                .accessibilityIdentifier("ask.history.confirmDelete")
                Button("Keep it", role: .cancel) { deleteProof = nil }
            } message: { proof in
                Text("Delete \"\(proof.title.isEmpty ? "Untitled" : proof.title)\" and its \(proof.message_count) messages? This can't be undone.")
            }
        }
        .permissionSheet($permission)
        .task { await load() }
        .presentationDetents([.medium, .large])
        .presentationBackground(theme.inkOverlay)
    }

    @ViewBuilder
    private var content: some View {
        if let conversations {
            if conversations.isEmpty {
                MXEmptyState(title: "None yet.", next: "Conversations you start here or on the computer show up here.")
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                    .listRowInsets(EdgeInsets())
            } else {
                ForEach(conversations) { summary in
                    row(summary)
                        .listRowBackground(summary.id == currentID ? theme.inkLamp : Color.clear)
                        .listRowSeparatorTint(theme.ruleSoft)
                        .listRowInsets(EdgeInsets(top: 0, leading: MXSpace.pageX, bottom: 0, trailing: MXSpace.pageX))
                        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                            Button(role: .destructive) {
                                Task { await previewDelete(summary) }
                            } label: {
                                Label("Delete", systemImage: MXGlyph.trash.systemName)
                            }
                        }
                        .contextMenu {
                            Button(role: .destructive) {
                                Task { await previewDelete(summary) }
                            } label: {
                                Label("Delete", systemImage: MXGlyph.trash.systemName)
                            }
                        }
                }
            }
        } else if let loadError {
            MXErrorState(
                title: "Could not load conversations.",
                fixTitle: "Try again",
                onFix: { Task { await load() } },
                details: loadError
            )
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
            .listRowInsets(EdgeInsets())
        } else {
            MXSkeletonList(isLoading: true, rowCount: 5, hasLead: false) { EmptyView() }
                .listRowBackground(Color.clear)
                .listRowSeparator(.hidden)
                .listRowInsets(EdgeInsets())
        }
    }

    private func row(_ summary: MxrAskConversationSummary) -> some View {
        Button {
            onOpen(summary.id)
        } label: {
            HStack(alignment: .center, spacing: MXSpace.m) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(summary.title.isEmpty ? "Untitled" : summary.title)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                    Text(summary.statusLine)
                        .mxFont(.meta)
                        .foregroundStyle(summary.pending_count > 0 ? theme.cue : theme.text2)
                }
                Spacer(minLength: MXSpace.s)
                if deletingID == summary.id {
                    ProgressView().controlSize(.small)
                } else {
                    MXRowTime(MXDate.relativeShort(summary.updatedDate))
                }
            }
            .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("ask.history.\(summary.id)")
    }

    private func load() async {
        isLoading = true
        defer { isLoading = false }
        do {
            conversations = try await store.api.fetchAskConversations(limit: 50)
            loadError = nil
        } catch {
            if conversations == nil { loadError = error.localizedDescription }
        }
    }

    private func previewDelete(_ summary: MxrAskConversationSummary) async {
        deletingID = summary.id
        defer { deletingID = nil }
        do {
            deleteProof = try await store.api.deleteAskConversation(id: summary.id, dryRun: true)
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Could not delete this conversation. \(error.localizedDescription)",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }

    private func delete(_ proof: MxrAskDeleteResult) async {
        deleteProof = nil
        deletingID = proof.conversation_id
        defer { deletingID = nil }
        do {
            let result = try await store.api.deleteAskConversation(id: proof.conversation_id, dryRun: false)
            if result.deleted {
                conversations?.removeAll { $0.id == proof.conversation_id }
                onDeleted(proof.conversation_id)
                store.showToast(UndoToastState(message: "Conversation deleted", glyphName: MXGlyph.trash.systemName, canUndo: false))
            }
        } catch {
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Could not delete this conversation. \(error.localizedDescription)",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }
}
