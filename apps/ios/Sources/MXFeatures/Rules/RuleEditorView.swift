import SwiftUI

public struct RuleEditorView: View {
    private enum LoadState: Equatable {
        case loading
        case loaded
        case failed(String)
    }

    private enum PreviewState: Equatable {
        case idle
        case loading(RulePreviewPlan)
        case loaded(RulePreviewPlan, MxrRulePreview)
        case failed(RulePreviewPlan, String)
    }

    private enum HistoryState: Equatable {
        case loading
        case loaded([MxrRuleHistoryEntry])
        case failed(String)
    }

    private enum ProofKind: String, Identifiable {
        case apply
        case deleteCategories

        var id: String { rawValue }
    }

    private struct PreviewKey: Hashable {
        let plan: RulePreviewPlan
        let reload: Int
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    @State private var ruleKey: String?
    @State private var saved: MxrRuleForm?
    @State private var form = MxrRuleForm()
    @State private var loadState: LoadState
    @State private var didStart = false
    @State private var preview: PreviewState = .idle
    @State private var previewReload = 0
    @State private var history: HistoryState = .loading
    @State private var categories: [MxrPersonalCategory] = []
    @State private var fieldErrors: [RuleField: String] = [:]
    @State private var formError: String?
    @State private var isSaving = false
    @State private var isApplying = false
    @State private var isDeleting = false
    @State private var deletingPreview = false
    @State private var proof: ProofKind?
    @State private var confirmsDelete = false
    @State private var permission: MxrPermissionRequired?
    @State private var previewPermission: MxrPermissionRequired?

    public init(ruleID: String?) {
        _ruleKey = State(initialValue: ruleID)
        _loadState = State(initialValue: ruleID == nil ? .loaded : .loading)
    }

    private var service: RulesService { RulesService(store: store) }

    private var isNew: Bool { saved == nil }

    private var isCategory: Bool { RuleEditorRules.isCategory(form: form, saved: saved) }

    private var isSorting: Bool { RuleEditorRules.isSorting(form: form, saved: saved) }

    private var plan: RulePreviewPlan {
        guard loadState == .loaded else { return .empty }
        return RulePreviewPlan.make(form: form, saved: saved, savedKey: ruleKey, deleting: deletingPreview)
    }

    private var currentPreview: MxrRulePreview? {
        if case .loaded(let previewPlan, let result) = preview, previewPlan == plan { return result }
        return nil
    }

    private var parsedActions: [MxrRuleMailAction]? { MxrRuleActions.mailActions(form.action) }

    private var isBusy: Bool { isSaving || isApplying || isDeleting }

    private var canApply: Bool {
        guard let currentPreview, !isBusy else { return false }
        if isSorting {
            return currentPreview.token != nil && (isCategory || !currentPreview.matches.isEmpty)
        }
        return parsedActions != nil && !currentPreview.matches.isEmpty
    }

    public var body: some View {
        ScrollView {
            switch loadState {
            case .loading:
                MXSkeletonList(isLoading: true, rowCount: 5, hasLead: false) { EmptyView() }
            case .failed(let message):
                MXErrorState(
                    title: "Could not load this rule.",
                    stillWorks: "It still runs during sync.",
                    fixTitle: "Try again",
                    onFix: { Task { await loadRule() } },
                    details: message
                )
            case .loaded:
                editor
                    .padding(.bottom, MXSpace.xxl)
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle(saved?.name ?? (ruleKey == nil ? "New rule" : "Rule"))
        .toolbar {
            if !isNew {
                ToolbarItem(placement: .primaryAction) {
                    Menu {
                        Button(role: .destructive) {
                            confirmsDelete = true
                        } label: {
                            Label("Delete rule", systemImage: MXGlyph.trash.systemName)
                        }
                        .accessibilityIdentifier("rules.delete")
                    } label: {
                        MXIcon(.more, size: .toolbar)
                            .foregroundStyle(theme.text1)
                    }
                    .disabled(isBusy)
                    .accessibilityLabel("More")
                    .accessibilityIdentifier("rules.more")
                }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if loadState == .loaded {
                saveBar
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .task {
            guard !didStart else { return }
            didStart = true
            await start()
        }
        .task(id: PreviewKey(plan: plan, reload: previewReload)) {
            await runPreview(plan)
        }
        .onChange(of: form) { _, newForm in
            let remaining = RuleEditorRules.fieldErrors(form: newForm, saved: saved)
            fieldErrors = fieldErrors.filter { remaining[$0.key] != nil }
            formError = nil
        }
        .confirmationDialog(
            "Delete \(saved?.name ?? "this rule")?",
            isPresented: $confirmsDelete,
            titleVisibility: .visible
        ) {
            Button("Delete rule", role: .destructive) {
                if isCategory {
                    deletingPreview = true
                    proof = .deleteCategories
                } else {
                    Task { await deleteRule() }
                }
            }
            .accessibilityIdentifier("rules.delete.confirm")
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(isCategory
                ? "Preview removal of this rule's category sources. Manual choices and other rules stay."
                : "The rule stops running. Mail it already changed stays as it is.")
        }
        .sheet(item: $proof, onDismiss: { deletingPreview = false }) { kind in
            proofSheet(kind)
        }
        .permissionSheet($permission)
    }

    private var editor: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let formError {
                HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                    MXIcon(.warning, size: .meta)
                        .accessibilityHidden(true)
                    Text(formError)
                        .mxFont(.body)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .foregroundStyle(theme.danger)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.l)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("rules.error")
            }
            MXSectionHeader("Definition")
            definition
            MXSectionHeader("Dry run", detail: previewCountDetail)
            previewSection
            if !isNew {
                MXSectionHeader("History")
                historySection
            }
        }
    }

    private var definition: some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            field("Name", error: fieldErrors[.name]) {
                inputBox(hasError: fieldErrors[.name] != nil) {
                    TextField("Archive newsletters", text: $form.name)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .submitLabel(.next)
                        .accessibilityIdentifier("rules.field.name")
                }
            }

            field("Account", hint: "Sorting needs one account. Every action in this rule uses this scope.", error: fieldErrors[.account]) {
                accountMenu
            }

            field(
                "When a message matches",
                hint: !isCategory && isSorting
                    ? "Header conditions, such as from:news@example.com subject:weekly. Body and link conditions do not work for sorting."
                    : "Search syntax, such as from:news@example.com older_than:7d.",
                error: fieldErrors[.condition]
            ) {
                inputBox(hasError: fieldErrors[.condition] != nil) {
                    TextField("from:news@example.com", text: $form.condition, axis: .vertical)
                        .lineLimit(1...4)
                        .mxFont(.body, mono: true)
                        .foregroundStyle(theme.text1)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("rules.field.condition")
                }
            }

            field(
                "Do",
                hint: "Separate actions with commas. Use add-category:ID or remove-category:ID for local categories. Lower priority numbers win category conflicts.",
                error: fieldErrors[.action]
            ) {
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    inputBox(hasError: fieldErrors[.action] != nil) {
                        TextField("mark-read,archive", text: $form.action, axis: .vertical)
                            .lineLimit(1...3)
                            .mxFont(.body, mono: true)
                            .foregroundStyle(theme.text1)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .accessibilityIdentifier("rules.field.action")
                    }
                    if !form.action.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        Text(MxrRuleActions.describe(form.action, categories: categories))
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                    }
                    presets
                    if !categories.isEmpty {
                        categoryMenu
                    }
                }
            }

            field("Priority", hint: "Lower runs first.", error: nil) {
                inputBox(hasError: false) {
                    TextField("100", value: $form.priority, format: .number)
                        .mxFont(.body)
                        .monospacedDigit()
                        .foregroundStyle(theme.text1)
                        .keyboardType(.numbersAndPunctuation)
                        .accessibilityIdentifier("rules.field.priority")
                }
                .frame(maxWidth: 140, alignment: .leading)
            }

            Toggle(isOn: $form.enabled) {
                Text("Run during sync")
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
            }
            .tint(theme.signal)
            .frame(minHeight: MXHit.min)
            .accessibilityIdentifier("rules.field.enabled")
        }
        .disabled(isBusy)
        .padding(.horizontal, MXSpace.pageX)
    }

    private var accountMenu: some View {
        let lockedToAccount = !isCategory && saved?.account_id != nil
        let selectedName = form.account_id.flatMap { id in store.accounts.first { $0.id == id }?.name } ?? form.account_id
        return Menu {
            Button {
                form.account_id = nil
            } label: {
                if form.account_id == nil {
                    Label("All accounts", systemImage: MXGlyph.check.systemName)
                } else {
                    Text("All accounts")
                }
            }
            .disabled(lockedToAccount)
            ForEach(store.accounts) { account in
                Button {
                    form.account_id = account.id
                } label: {
                    if form.account_id == account.id {
                        Label(account.name, systemImage: MXGlyph.check.systemName)
                    } else {
                        Text(account.name)
                    }
                }
            }
        } label: {
            inputBox(hasError: fieldErrors[.account] != nil) {
                HStack {
                    Text(selectedName ?? "All accounts")
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                    Spacer(minLength: MXSpace.s)
                    MXIcon(.chevronDown, size: .meta)
                        .foregroundStyle(theme.text3)
                        .accessibilityHidden(true)
                }
            }
        }
        .accessibilityLabel("Account, \(selectedName ?? "All accounts")")
        .accessibilityIdentifier("rules.field.account")
    }

    private var presets: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: MXSpace.s) {
                ForEach(RuleEditorRules.sortingPresets, id: \.action) { preset in
                    MXFilterChip(preset.title, isOn: form.action == preset.action) {
                        form.action = preset.action
                    }
                }
                ForEach(RuleEditorRules.actionPresets, id: \.self) { preset in
                    MXFilterChip(MxrRuleActions.describe(preset), isOn: form.action == preset) {
                        form.action = preset
                    }
                }
            }
        }
        .accessibilityIdentifier("rules.presets")
    }

    private var categoryMenu: some View {
        Menu {
            ForEach(categories) { category in
                Button(category.name) {
                    form.action = MxrRuleActions.chooseCategoryAction(form.action, categoryID: category.id)
                }
            }
        } label: {
            HStack(spacing: MXSpace.xs) {
                MXIcon(.label, size: .meta)
                    .accessibilityHidden(true)
                Text("Add a local category")
                    .mxFont(.control)
            }
            .foregroundStyle(theme.signal)
            .frame(minHeight: MXHit.min)
        }
        .accessibilityIdentifier("rules.field.category")
    }

    private var saveBar: some View {
        VStack(spacing: 0) {
            MXHairline()
            Button {
                Task { await save() }
            } label: {
                HStack(spacing: MXSpace.s) {
                    if isSaving {
                        ProgressView().tint(theme.onSignal)
                    }
                    Text(isNew ? "Save rule" : "Save changes")
                }
            }
            .buttonStyle(.mxPrimaryFullWidth)
            .disabled(isBusy)
            .accessibilityIdentifier("rules.save")
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.m)
        }
        .background(theme.inkDesk.ignoresSafeArea(edges: .bottom))
    }

    private var previewCountDetail: String? {
        guard let currentPreview else { return nil }
        let count = currentPreview.messageIDs.count
        return count == 1 ? "1 message" : "\(count) messages"
    }

    @ViewBuilder
    private var previewSection: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            Text(previewDescription)
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
                .fixedSize(horizontal: false, vertical: true)
            if let note = previewNote {
                Text(note)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.bottom, MXSpace.s)

        switch plan {
        case .empty:
            previewMessage("Nothing to preview.", detail: "Write a condition to see which messages this rule would change.")
        case .needsSortingDetails:
            previewMessage(
                "Nothing to preview yet.",
                detail: isCategory
                    ? "Add a name and a condition to preview this category rule."
                    : "Add a name and choose one account to preview sorting."
            )
        default:
            previewResults
        }
    }

    @ViewBuilder
    private var previewResults: some View {
        if let currentPreview {
            if currentPreview.matches.isEmpty {
                previewMessage("No matches.", detail: "This rule would not change any message now.")
            } else {
                let shown = isSorting ? currentPreview.matches : Array(currentPreview.matches.prefix(50))
                Text("\(previewCountDetail ?? "") would get: \(MxrRuleActions.describe(form.action, categories: categories))")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.bottom, MXSpace.xs)
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(shown) { match in
                        matchRow(match)
                    }
                }
            }
            if isCategory || !currentPreview.matches.isEmpty {
                MXSecondaryButton(applyTitle(currentPreview), glyph: .check, fullWidth: true) {
                    deletingPreview = false
                    proof = .apply
                }
                .disabled(!canApply)
                .accessibilityIdentifier("rules.apply")
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.m)
            }
        } else if case .failed(let failedPlan, _) = preview, failedPlan == plan, let previewPermission {
            PermissionNeededView(permission: previewPermission) { previewReload += 1 }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.s)
        } else if case .failed(let failedPlan, let message) = preview, failedPlan == plan {
            MXErrorState(
                title: "The dry run failed.",
                stillWorks: "Your rule is not changed.",
                fixTitle: "Try again",
                onFix: { previewReload += 1 },
                details: message
            )
        } else {
            MXSkeletonList(isLoading: true, rowCount: 3, hasLead: false) { EmptyView() }
        }
    }

    private func applyTitle(_ preview: MxrRulePreview) -> String {
        let count = preview.messageIDs.count
        return count == 1 ? "Apply to 1 message" : "Apply to \(count) messages"
    }

    private var previewDescription: String {
        switch plan {
        case .sorting, .categories:
            return "See where matching mail will go. Your manual choices stay."
        case .dryRun:
            return "The server's dry run of the saved rule."
        case .search:
            return "Messages that match the unsaved condition. Save to run the server's dry run."
        case .empty, .needsSortingDetails:
            return "Preview what a rule matches before you save or apply it."
        }
    }

    private var previewNote: String? {
        if isSorting, let currentPreview {
            let scope = currentPreview.complete
                ? "Complete selection."
                : "Sample of the newest \(currentPreview.scanLimit) messages. Older mail is not included."
            let notice = currentPreview.notice?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return notice.isEmpty ? scope : "\(scope) \(notice)"
        }
        if !isSorting, parsedActions == nil, !form.action.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return "Apply now works with archive, trash, spam, star, read, unread, label:Name, unlabel:Name and move:Name. The server still runs other actions during sync."
        }
        if !isSorting, let currentPreview, !currentPreview.complete, let notice = currentPreview.notice {
            return notice
        }
        return nil
    }

    private func previewMessage(_ title: String, detail: String) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            Text(title)
                .mxFont(.bodyStrong)
                .foregroundStyle(theme.text1)
            Text(detail)
                .mxFont(.body)
                .foregroundStyle(theme.text2)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    private func matchRow(_ match: MxrRulePreviewMatch) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xxs) {
            Text(matchTitle(match))
                .mxFont(.body)
                .foregroundStyle(theme.text1)
                .lineLimit(1)
            Text(matchDetail(match))
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
                .lineLimit(2)
        }
        .padding(.horizontal, MXSpace.rowX)
        .padding(.vertical, MXSpace.s)
        .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
        .overlay(alignment: .bottom) {
            MXHairline()
                .padding(.leading, MXSpace.rowX)
        }
        .accessibilityElement(children: .combine)
    }

    private func matchTitle(_ match: MxrRulePreviewMatch) -> String {
        let subject = match.subject.trimmingCharacters(in: .whitespacesAndNewlines)
        let title = subject.isEmpty ? "(no subject)" : subject
        if let category = match.categoryName { return "\(category): \(title)" }
        return title
    }

    private func matchDetail(_ match: MxrRulePreviewMatch) -> String {
        var parts = [match.from]
        if let before = match.before, let after = match.after {
            parts.append("\(before) to \(after)")
        }
        if let reason = match.reason, !reason.isEmpty { parts.append(reason) }
        if match.blocked { parts.append("Personal choice kept") }
        return parts.joined(separator: " · ")
    }

    @ViewBuilder
    private var historySection: some View {
        switch history {
        case .loading:
            MXSkeletonList(isLoading: true, rowCount: 3, hasLead: false) { EmptyView() }
        case .failed(let message):
            MXErrorState(
                title: "Could not load history.",
                stillWorks: "The rule still runs during sync.",
                fixTitle: "Try again",
                onFix: { Task { await loadHistory() } },
                details: message
            )
        case .loaded(let entries):
            if entries.isEmpty {
                previewMessage("No runs recorded yet.", detail: "Runs show here after the rule changes mail during sync.")
            } else {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(entries) { entry in
                        historyRow(entry)
                    }
                }
            }
        }
    }

    private func historyRow(_ entry: MxrRuleHistoryEntry) -> some View {
        let actions = entry.actions_applied.isEmpty
            ? "No actions"
            : MxrRuleActions.describe(entry.actions_applied.joined(separator: ","), categories: categories)
        var meta = "Message \(entry.message_id.prefix(8))"
        if let error = entry.error, !error.isEmpty { meta += " · \(error)" }
        let when = entry.date.map { MXDate.relativeShort($0) } ?? entry.timestamp
        return HStack(alignment: .firstTextBaseline, spacing: MXSpace.m) {
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                Text(actions)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .lineLimit(1)
                Text(meta)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .lineLimit(2)
            }
            Spacer(minLength: MXSpace.s)
            if entry.success {
                MXRowTime(when)
            } else {
                MXRowTime("Failed", tone: .danger)
            }
        }
        .padding(.horizontal, MXSpace.rowX)
        .padding(.vertical, MXSpace.s)
        .frame(minHeight: MXHit.min)
        .overlay(alignment: .bottom) {
            MXHairline()
                .padding(.leading, MXSpace.rowX)
        }
        .accessibilityElement(children: .combine)
    }

    private func field<Content: View>(
        _ label: String,
        hint: String? = nil,
        error: String?,
        @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            Text(label)
                .mxFont(.eyebrow)
                .foregroundStyle(theme.text3)
            content()
            if let error {
                Text(error)
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
                    .fixedSize(horizontal: false, vertical: true)
            } else if let hint {
                Text(hint)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func inputBox<Content: View>(hasError: Bool, @ViewBuilder content: () -> Content) -> some View {
        content()
            .padding(.horizontal, MXSpace.m)
            .padding(.vertical, MXSpace.s)
            .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
            .background(theme.inkFill)
            .overlay(
                RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                    .strokeBorder(hasError ? theme.danger : theme.inputBorder, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
    }

    private func proofSheet(_ kind: ProofKind) -> some View {
        let ready = currentPreview
        let matches = ready?.matches ?? []
        let waiting = ready == nil || (isSorting && ready?.token == nil)
        let count = ready?.messageIDs.count ?? 0
        let countText = count == 1 ? "1 message" : "\(count) messages"
        return MXProofSheet(
            title: kind == .deleteCategories ? "Delete \(saved?.name ?? "rule")?" : "Apply to \(countText)?",
            explanation: proofExplanation(kind),
            items: matches.map { MXProofItem(id: $0.id, primary: $0.from, secondary: matchTitle($0)) },
            applyTitle: kind == .deleteCategories ? "Delete rule" : "Apply now",
            isApplying: isApplying || waiting,
            onApply: { Task { await apply(kind) } },
            onCancel: { proof = nil }
        )
        .accessibilityIdentifier("rules.proof")
        .interactiveDismissDisabled(isApplying)
    }

    private func proofExplanation(_ kind: ProofKind) -> String {
        if kind == .deleteCategories {
            return "Deletes the rule and removes only its category sources from this preview."
        }
        if isCategory {
            return "Saves the rule and updates its category sources for exactly this selection. Manual choices win."
        }
        if isSorting {
            return "Saves this rule and applies only its sorting to exactly this preview. Personal choices stay."
        }
        let runs = "Runs \(MxrRuleActions.describe(form.action, categories: categories).lowercased()) on exactly these messages. You can undo from the toast."
        if let currentPreview, !currentPreview.complete, let notice = currentPreview.notice {
            return "\(runs) \(notice)"
        }
        return runs
    }

    private func start() async {
        async let loadedCategories = try? service.categories()
        if ruleKey != nil {
            await loadRule()
        }
        categories = await loadedCategories ?? []
    }

    private func loadRule() async {
        guard let ruleKey else { return }
        loadState = .loading
        do {
            let loaded = try await service.form(ruleKey)
            saved = loaded
            form = loaded
            loadState = .loaded
            await loadHistory()
        } catch {
            loadState = .failed(RulesService.message(for: error))
        }
    }

    private func loadHistory() async {
        guard let ruleKey else { return }
        if case .loaded = history {} else { history = .loading }
        do {
            history = .loaded(try await service.history(ruleKey))
        } catch {
            history = .failed(RulesService.message(for: error))
        }
    }

    private func runPreview(_ plan: RulePreviewPlan) async {
        switch plan {
        case .empty, .needsSortingDetails:
            preview = .idle
            return
        default:
            break
        }
        try? await Task.sleep(for: .milliseconds(350))
        guard !Task.isCancelled else { return }
        preview = .loading(plan)
        do {
            let result = try await service.preview(plan)
            guard !Task.isCancelled else { return }
            previewPermission = nil
            preview = result.map { .loaded(plan, $0) } ?? .idle
        } catch {
            guard !Task.isCancelled else { return }
            previewPermission = MxrPermissionRequired.from(error)
            preview = .failed(plan, RulesService.message(for: error))
        }
    }

    private func save() async {
        let errors = RuleEditorRules.fieldErrors(form: form, saved: saved)
        fieldErrors = errors
        guard errors.isEmpty else {
            MXHaptics.shared.failure()
            return
        }
        if isCategory {
            deletingPreview = false
            proof = .apply
            return
        }
        if service.isSample {
            service.showSampleNotice()
            return
        }
        guard !isBusy else { return }
        isSaving = true
        defer { isSaving = false }
        formError = nil
        do {
            let result = try await service.save(form, existing: ruleKey)
            store.showToast(UndoToastState(message: "Saved \(form.name)", glyphName: MXGlyph.check.systemName, canUndo: false))
            await reload(savedRuleID: result.id)
        } catch {
            show(error: error)
        }
    }

    private func reload(savedRuleID: String) async {
        ruleKey = savedRuleID
        if let fresh = try? await service.form(savedRuleID) {
            saved = fresh
            form = fresh
        } else {
            var fallback = form
            fallback.id = savedRuleID
            saved = fallback
            form = fallback
        }
        previewReload += 1
        await loadHistory()
    }

    private func show(error: Error) {
        MXHaptics.shared.failure()
        if let needed = MxrPermissionRequired.from(error) {
            permission = needed
            return
        }
        let message = RulesService.message(for: error)
        if error is MxrRuleApplyError {
            formError = message
        } else if let field = RuleEditorRules.field(forServerError: message) {
            fieldErrors[field] = message
        } else {
            formError = message
        }
    }

    private func apply(_ kind: ProofKind) async {
        let activePlan = plan
        guard let ready = currentPreview, !isApplying else { return }
        if service.isSample {
            proof = nil
            service.showSampleNotice()
            return
        }
        isApplying = true
        defer { isApplying = false }
        formError = nil
        do {
            if isSorting {
                guard let token = ready.token else { return }
                let result = try await service.applySorting(activePlan, token: token)
                proof = nil
                MXHaptics.shared.screeningChoice()
                if kind == .deleteCategories {
                    store.showToast(UndoToastState(message: "Deleted the rule and updated categories", glyphName: MXGlyph.trash.systemName, canUndo: false))
                    await store.refreshAll()
                    dismiss()
                    return
                }
                let sortedCount = result.messageIDs.count
                let message = isCategory
                    ? "Saved the rule and updated categories"
                    : (sortedCount == 1 ? "Sorted 1 message" : "Sorted \(sortedCount) messages")
                store.showToast(UndoToastState(message: message, glyphName: MXGlyph.check.systemName, canUndo: false))
                if let ruleID = result.ruleID {
                    await reload(savedRuleID: ruleID)
                }
                await store.refreshAll()
            } else {
                guard let actions = parsedActions else { return }
                let ids = ready.messageIDs
                let result = try await service.applyMailActions(actions, messageIDs: ids)
                proof = nil
                MXHaptics.shared.screeningChoice()
                let applied = result.succeeded ?? ids.count
                let mutationIDs = result.mutationIDs
                let store = self.store
                store.showToast(UndoToastState(
                    message: applied == 1 ? "Applied to 1 message" : "Applied to \(applied) messages",
                    glyphName: MXGlyph.check.systemName,
                    canUndo: result.canUndo
                ) {
                    guard !mutationIDs.isEmpty else { return }
                    do {
                        try await store.api.undoMutations(mutationIDs)
                    } catch {
                        ModeFeedback.failed(store, error, "Could not undo.")
                    }
                    await store.refreshAll()
                })
                previewReload += 1
                await store.refreshAll()
            }
        } catch {
            proof = nil
            previewReload += 1
            show(error: error)
            if error is MxrRuleApplyError { await store.refreshAll() }
        }
    }

    private func deleteRule() async {
        guard let ruleKey, !isBusy else { return }
        if service.isSample {
            service.showSampleNotice()
            return
        }
        isDeleting = true
        defer { isDeleting = false }
        do {
            try await service.delete(ruleKey)
            store.showToast(UndoToastState(message: "Deleted \(saved?.name ?? "rule")", glyphName: MXGlyph.trash.systemName, canUndo: false))
            dismiss()
        } catch {
            show(error: error)
        }
    }
}
