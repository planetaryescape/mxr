import SwiftUI

public struct RulesListView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    @State private var rules: [MxrRuleSummary]?
    @State private var loadError: String?
    @State private var isLoading = false
    @State private var togglingIDs: Set<String> = []
    @State private var deleteTarget: MxrRuleSummary?
    @State private var isDeleting = false
    @State private var permission: MxrPermissionRequired?

    private let onNavigate: (AppRoute) -> Void

    public init(onNavigate: @escaping (AppRoute) -> Void) {
        self.onNavigate = onNavigate
    }

    private var service: RulesService { RulesService(store: store) }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                content
            }
            .padding(.bottom, MXSpace.xxl)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .refreshable { await load() }
        .mxInlineTitle("Rules")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button {
                    onNavigate(.rule(ruleID: nil))
                } label: {
                    MXIcon(.compose, size: .toolbar)
                        .foregroundStyle(theme.signal)
                }
                .accessibilityLabel("New rule")
                .accessibilityIdentifier("rules.new")
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .permissionSheet($permission)
        .onAppear { Task { await load() } }
        .confirmationDialog(
            deleteTarget.map { "Delete \($0.name)?" } ?? "Delete rule?",
            isPresented: Binding(
                get: { deleteTarget != nil },
                set: { if !$0 { deleteTarget = nil } }
            ),
            titleVisibility: .visible,
            presenting: deleteTarget
        ) { rule in
            Button("Delete rule", role: .destructive) {
                Task { await delete(rule) }
            }
            .accessibilityIdentifier("rules.delete.confirm")
            Button("Cancel", role: .cancel) { deleteTarget = nil }
        } message: { _ in
            Text("The rule stops running. Mail it already changed stays as it is.")
        }
    }

    @ViewBuilder
    private var content: some View {
        if let rules {
            if rules.isEmpty {
                MXEmptyState(
                    title: "No rules yet.",
                    next: "Write a condition, check the dry run, then save it.",
                    action: MXEmptyStateAction("Create a rule", glyph: .compose) {
                        onNavigate(.rule(ruleID: nil))
                    }
                )
            } else {
                Text("\(rules.count == 1 ? "1 rule" : "\(rules.count) rules"). The lowest priority number runs first.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.l)
                    .padding(.bottom, MXSpace.s)
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(rules) { rule in
                        row(rule)
                        MXHairline()
                            .padding(.leading, MXSpace.rowX)
                    }
                }
            }
        } else if let loadError {
            MXErrorState(
                title: "Could not load rules.",
                stillWorks: "Your rules still run during sync.",
                fixTitle: "Try again",
                onFix: { Task { await load() } },
                details: loadError
            )
        } else {
            MXSkeletonList(isLoading: true, rowCount: 5, hasLead: false) { EmptyView() }
        }
    }

    private func row(_ rule: MxrRuleSummary) -> some View {
        let summary = RuleEditorRules.summary(condition: rule.condition, action: rule.action)
        let canToggle = rule.form != nil && !togglingIDs.contains(rule.id)
        return HStack(alignment: .center, spacing: MXSpace.m) {
            Button {
                onNavigate(.rule(ruleID: rule.id))
            } label: {
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    Text(rule.name)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(rule.enabled ? theme.text1 : theme.text2)
                        .lineLimit(1)
                    Text(summary.when)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .lineLimit(1)
                    Text(summary.then)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .lineLimit(1)
                    Text(meta(rule))
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .lineLimit(1)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityElement(children: .combine)
            .accessibilityHint("Opens the rule")
            .accessibilityIdentifier("rules.row.\(rule.id)")

            Toggle(isOn: Binding(
                get: { rule.enabled },
                set: { enabled in Task { await setEnabled(rule, enabled: enabled) } }
            )) {
                Text(rule.enabled ? "Disable \(rule.name)" : "Enable \(rule.name)")
            }
            .labelsHidden()
            .tint(theme.signal)
            .disabled(!canToggle)
            .accessibilityIdentifier("rules.toggle.\(rule.id)")
        }
        .padding(.horizontal, MXSpace.rowX)
        .padding(.vertical, MXSpace.m)
        .frame(minHeight: MXHit.min)
        .contextMenu {
            Button {
                onNavigate(.rule(ruleID: rule.id))
            } label: {
                Label("Edit", systemImage: MXGlyph.edit.systemName)
            }
            Button(role: .destructive) {
                requestDelete(rule)
            } label: {
                Label("Delete", systemImage: MXGlyph.trash.systemName)
            }
        }
        .accessibilityAction(named: Text("Delete")) { requestDelete(rule) }
    }

    private func meta(_ rule: MxrRuleSummary) -> String {
        let parts = ["Priority \(rule.priority)", rule.enabled ? nil : "Off", rule.runSummary()]
        return parts.compactMap { $0 }.joined(separator: " · ")
    }

    private func load() async {
        guard !isLoading else { return }
        isLoading = true
        defer { isLoading = false }
        do {
            rules = try await service.rules()
            loadError = nil
        } catch {
            if rules == nil { loadError = RulesService.message(for: error) }
        }
    }

    private func requestDelete(_ rule: MxrRuleSummary) {
        if MxrRuleActions.hasCategoryActions(rule.action ?? "") {
            onNavigate(.rule(ruleID: rule.id))
            return
        }
        deleteTarget = rule
    }

    private func setEnabled(_ rule: MxrRuleSummary, enabled: Bool) async {
        if MxrRuleActions.hasCategoryActions(rule.action ?? "") {
            onNavigate(.rule(ruleID: rule.id))
            return
        }
        if service.isSample {
            service.showSampleNotice()
            return
        }
        togglingIDs.insert(rule.id)
        defer { togglingIDs.remove(rule.id) }
        do {
            try await service.setEnabled(rule, enabled: enabled)
            store.showToast(UndoToastState(
                message: "\(rule.name) \(enabled ? "on" : "off")",
                glyphName: MXGlyph.check.systemName,
                canUndo: false
            ))
            await load()
        } catch {
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Could not update \(rule.name). \(RulesService.message(for: error))",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }

    private func delete(_ rule: MxrRuleSummary) async {
        deleteTarget = nil
        if service.isSample {
            service.showSampleNotice()
            return
        }
        guard !isDeleting else { return }
        isDeleting = true
        defer { isDeleting = false }
        do {
            try await service.delete(rule.id)
            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                rules?.removeAll { $0.id == rule.id }
            }
            store.showToast(UndoToastState(message: "Deleted \(rule.name)", glyphName: MXGlyph.trash.systemName, canUndo: false))
            await load()
        } catch {
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Delete failed. \(RulesService.message(for: error))",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }
}
