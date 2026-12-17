import SwiftUI

public enum AppRoute: Hashable, Sendable {
    case thread(threadID: String, listThreadIDs: [String] = [], index: Int = 0)
    case person(personKey: String, accountID: String?, initialTopicID: String? = nil)
    case todo(todoID: String)
    case readingItem(itemKey: String, listKeys: [String] = [], index: Int = 0)
    case record(recordID: String)
    case arrivals(initialTab: String = "since")
    case updates
    case archive
    case mailbox(lensKind: String, title: String, labelID: String? = nil, labelColor: String? = nil)
    case settings
    case accounts
    case search
    case messages
    case todos
    case reading
    case screener
    case rules
    case rule(ruleID: String?)
    case accountDetail(accountID: String)
    case addAccount
    case settingsSection(SettingsSectionID)
    case owed
    case focus
    case deliveries
    case promises
    case activity
    case analytics
    case analyticsDashboard(id: String)
    case ask(initialQuestion: String? = nil)
    case sender(email: String, accountID: String? = nil, name: String? = nil)
    case subscriptions
    case jobs
    case diagnostics
    case invites
    case recovery

    public var showsShellBar: Bool {
        switch self {
        case .updates, .archive, .mailbox, .messages, .todos, .reading, .arrivals, .subscriptions:
            return true
        case .owed, .deliveries, .promises, .activity, .analytics:
            return true
        case .thread, .person, .todo, .readingItem, .record, .settings, .accounts, .search, .screener:
        case .thread, .person, .todo, .readingItem, .record, .settings, .accounts, .search, .screener,
             .ask, .sender, .jobs, .diagnostics, .invites, .recovery:
            return false
        case .rules, .rule:
            return false
        case .accountDetail, .addAccount, .settingsSection:
            return false
        case .focus, .analyticsDashboard:
            return false
        }
    }
}

public extension AppStore {
    var freshnessState: MXFreshnessState {
        if isSyncing { return .syncing }
        if isOffline {
            let label = lastSyncedAt.map { MXDate.time($0) } ?? "cached"
            return .offline(showing: label)
        }
        if let f = freshness, f.accounts.contains(where: { $0.health == "failing" }) {
            return .failing
        }
        let latest = freshness?.newest_message_at ?? lastSyncedAt ?? Date()
        let arrivalText = MXDate.relativeShort(latest)
        if pendingOutboxCount > 0 {
            return .pending(lastArrival: arrivalText, changes: pendingOutboxCount)
        }
        return .live(lastArrival: arrivalText)
    }

    var offlineBannerMessage: String? {
        if isSampleMode {
            return "Sample mail. Nothing here is real."
        }
        if isOffline {
            let at = lastSyncedAt.map { MXDate.time($0) } ?? "earlier"
            return "Offline. Showing mail from \(at)."
        }
        return lastErrorBanner
    }

    var themeMode: MXThemeMode {
        MXThemeMode(rawValue: themeModeRaw) ?? .midnight
    }

    var systemDarkTheme: MXThemeID {
        MXThemeID(rawValue: systemDarkThemeRaw) ?? .midnight
    }

    var systemLightTheme: MXThemeID {
        MXThemeID(rawValue: systemLightThemeRaw) ?? .light
    }

    var density: MXDensity {
        MXDensity(rawValue: densityRaw) ?? .regular
    }

    func accountSlot(for accountID: String) -> MXAccountSlot {
        if let acc = account(for: accountID), let slot = acc.color_slot {
            return MXAccountSlot.resolve(slot)
        }
        if let idx = accounts.firstIndex(where: { $0.id == accountID }) {
            return MXAccountSlot(index: idx)
        }
        return .sky
    }

    func accountTag(for accountID: String) -> String {
        account(for: accountID)?.shortTag ?? "M"
    }

    var isMixingAccounts: Bool {
        selectedAccountID == nil && accounts.count > 1
    }
}

public struct AccountMenuButton: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    public let onManageAccounts: () -> Void

    public init(onManageAccounts: @escaping () -> Void = {}) {
        self.onManageAccounts = onManageAccounts
    }

    public var body: some View {
        Menu {
            Button {
                store.selectedAccountID = nil
                Task { await store.refreshAll() }
            } label: {
                if store.selectedAccountID == nil {
                    Label("All accounts", systemImage: "checkmark")
                } else {
                    Text("All accounts")
                }
            }
            Divider()
            ForEach(store.accounts) { account in
                Button {
                    store.selectedAccountID = account.id
                    Task { await store.refreshAll() }
                } label: {
                    let label = "\(account.name) (\(account.email))"
                    if store.selectedAccountID == account.id {
                        Label(label, systemImage: "checkmark")
                    } else {
                        Text(label)
                    }
                }
            }
            Divider()
            Button("Manage accounts", action: onManageAccounts)
        } label: {
            HStack(spacing: 4) {
                if let active = store.selectedAccount {
                    MXAccountMark(
                        tag: active.shortTag,
                        slot: store.accountSlot(for: active.id)
                    )
                } else if !store.accounts.isEmpty {
                    HStack(spacing: 2) {
                        ForEach(store.accounts.prefix(3)) { acc in
                            MXAccountMark(
                                tag: acc.shortTag,
                                slot: store.accountSlot(for: acc.id)
                            )
                        }
                    }
                } else {
                    MXAccountMark(tag: "M", slot: .sky)
                }
                MXIcon(.chevronDown, size: .meta)
                    .foregroundStyle(theme.text3)
            }
            .frame(minWidth: MXHit.min, minHeight: MXHit.min)
            .contentShape(Rectangle())
        }
        .accessibilityLabel(store.selectedAccount?.name ?? "All accounts")
    }
}

public struct MoveToModeSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    public let messageID: String
    public let senderLabel: String
    public let subjectLabel: String
    public let initialSenderRule: Bool
    public let onMoved: (String) -> Void

    @State private var applyToSender: Bool

    public init(
        messageID: String,
        senderLabel: String,
        subjectLabel: String,
        initialSenderRule: Bool = false,
        onMoved: @escaping (String) -> Void = { _ in }
    ) {
        self.messageID = messageID
        self.senderLabel = senderLabel
        self.subjectLabel = subjectLabel
        self.initialSenderRule = initialSenderRule
        self.onMoved = onMoved
        self._applyToSender = State(initialValue: initialSenderRule)
    }

    private struct ModeOption: Identifiable {
        let id: String
        let title: String
        let subtitle: String
        let glyph: MXGlyph
    }

    private let options: [ModeOption] = [
        ModeOption(id: "messages", title: "Messages", subtitle: "People you write with", glyph: .messages),
        ModeOption(id: "todo", title: "To do", subtitle: "It asks you to do something", glyph: .todo),
        ModeOption(id: "updates", title: "Updates", subtitle: "A service telling you something", glyph: .updates),
        ModeOption(id: "reading", title: "Reading", subtitle: "Something you chose to read", glyph: .reading),
        ModeOption(id: "archive", title: "Archive", subtitle: "A receipt or record to keep", glyph: .archive)
    ]

    public var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 0) {
                Text(applyToSender ? "Move mail from \(senderLabel)" : "Move this email")
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.l)
                    .padding(.bottom, MXSpace.m)

                MXHairline()

                ForEach(options) { option in
                    Button {
                        MXHaptics.shared.screeningChoice()
                        let targetMode = option.id
                        let rule = applyToSender
                        dismiss()
                        onMoved(targetMode)
                        Task {
                            await store.moveMessage(
                                messageID: messageID,
                                toMode: targetMode,
                                senderRule: rule,
                                label: subjectLabel
                            )
                        }
                    } label: {
                        HStack(spacing: MXSpace.m) {
                            MXIcon(option.glyph, size: .row)
                                .foregroundStyle(theme.text2)
                                .frame(width: 28)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(option.title)
                                    .mxFont(.bodyStrong)
                                    .foregroundStyle(theme.text1)
                                Text(option.subtitle)
                                    .mxFont(.meta)
                                    .foregroundStyle(theme.text2)
                            }
                            Spacer()
                        }
                        .padding(.horizontal, MXSpace.pageX)
                        .frame(minHeight: 54)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.mxRow)
                }

                MXHairline()
                    .padding(.top, MXSpace.s)

                Toggle(isOn: $applyToSender) {
                    Text("Also teach mxr: mail like this from \(senderLabel) goes here")
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                }
                .tint(theme.signal)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.l)

                Spacer()
            }
            .background(theme.inkOverlay.ignoresSafeArea())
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

public struct SnoozeScheduleSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    public let title: String
    public let actionLabel: String
    public let onCommit: (Date, String) -> Void

    @State private var phrase: String = ""
    @State private var resolvedDate: Date?
    @State private var resolvedLabel: String?
    @State private var parseError: String?
    @State private var showDatePicker: Bool = false
    @State private var customDate: Date = Date().addingTimeInterval(3600 * 4)

    public init(
        title: String = "When should this come back?",
        actionLabel: String = "Schedule",
        onCommit: @escaping (Date, String) -> Void
    ) {
        self.title = title
        self.actionLabel = actionLabel
        self.onCommit = onCommit
    }

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.m) {
                    Text(title)
                        .mxFont(.title)
                        .foregroundStyle(theme.text1)

                    TextField("next thu 9am", text: $phrase)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .padding(.horizontal, MXSpace.m)
                        .frame(minHeight: MXHit.min)
                        .background(theme.inkFill)
                        .overlay(
                            RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                                .strokeBorder(theme.inputBorder, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
                        .onChange(of: phrase) { _, newValue in
                            Task { await resolve(newValue) }
                        }

                    if let resolvedLabel {
                        Text(resolvedLabel)
                            .mxFont(.meta)
                            .foregroundStyle(theme.signal)
                    } else if let parseError {
                        Text(parseError)
                            .mxFont(.meta)
                            .foregroundStyle(theme.danger)
                    }

                    MXHairline()

                    VStack(spacing: 0) {
                        ForEach(store.snoozePresets) { preset in
                            Button {
                                MXHaptics.shared.screeningChoice()
                                dismiss()
                                onCommit(preset.wakeAt, preset.label)
                            } label: {
                                HStack {
                                    Text(preset.label)
                                        .mxFont(.body)
                                        .foregroundStyle(theme.text1)
                                    Spacer()
                                    Text(preset.description ?? MXDate.received(preset.wakeAt))
                                        .mxFont(.meta)
                                        .foregroundStyle(theme.text2)
                                }
                                .frame(minHeight: MXHit.min)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.mxRow)
                        }

                        Button {
                            showDatePicker.toggle()
                        } label: {
                            HStack {
                                Text("Pick a date and time")
                                    .mxFont(.body)
                                    .foregroundStyle(theme.text1)
                                Spacer()
                                MXIcon(showDatePicker ? .chevronDown : .chevronRight, size: .meta)
                                    .foregroundStyle(theme.text3)
                            }
                            .frame(minHeight: MXHit.min)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.mxRow)

                        if showDatePicker {
                            DatePicker(
                                "Date and time",
                                selection: $customDate,
                                in: Date()...,
                                displayedComponents: [.date, .hourAndMinute]
                            )
                            .datePickerStyle(.graphical)
                            .tint(theme.signal)
                            .padding(.top, MXSpace.s)
                        }
                    }

                    MXPrimaryButton(actionLabel, fullWidth: true) {
                        if let resolvedDate, let resolvedLabel {
                            dismiss()
                            onCommit(resolvedDate, resolvedLabel)
                        } else if showDatePicker {
                            dismiss()
                            onCommit(customDate, MXDate.received(customDate))
                        } else if !phrase.trimmingCharacters(in: .whitespaces).isEmpty {
                            parseError = "Could not read that as a time."
                        } else if let first = store.snoozePresets.first {
                            dismiss()
                            onCommit(first.wakeAt, first.label)
                        }
                    }
                    .padding(.top, MXSpace.s)
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.l)
            }
            .background(theme.inkOverlay.ignoresSafeArea())
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(theme.text2)
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func resolve(_ input: String) async {
        let trimmed = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            resolvedDate = nil
            resolvedLabel = nil
            parseError = nil
            return
        }
        if !store.isSampleMode {
            if let resp = try? await store.api.resolveTimePhrase(trimmed), let d = resp.resolved_at {
                resolvedDate = d
                resolvedLabel = resp.label ?? MXDate.received(d)
                parseError = nil
                return
            }
        }
        let lower = trimmed.lowercased()
        let cal = Calendar.current
        let now = Date()
        if lower.contains("tomorrow") {
            let d = cal.date(byAdding: .day, value: 1, to: now) ?? now
            resolvedDate = d
            resolvedLabel = MXDate.received(d)
            parseError = nil
        } else if lower.contains("tonight") {
            let d = cal.date(bySettingHour: 21, minute: 0, second: 0, of: now) ?? now
            resolvedDate = d
            resolvedLabel = MXDate.received(d)
            parseError = nil
        } else if lower.contains("in 2h") {
            let d = now.addingTimeInterval(7200)
            resolvedDate = d
            resolvedLabel = MXDate.received(d)
            parseError = nil
        } else {
            resolvedDate = nil
            resolvedLabel = nil
            parseError = "Could not read that as a time."
        }
    }
}

public struct MakeTodoSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    public let messageID: String
    public let suggestedTitle: String

    @State private var title: String
    @State private var duePhrase: String = "tomorrow 9am"
    @State private var isSaving: Bool = false

    public init(messageID: String, suggestedTitle: String) {
        self.messageID = messageID
        self.suggestedTitle = suggestedTitle
        self._title = State(initialValue: suggestedTitle)
    }

    public var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: MXSpace.m) {
                Text("Make a to do")
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)

                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    Text("WHAT TO DO")
                        .mxFont(.eyebrow)
                        .foregroundStyle(theme.text3)
                    TextField("Follow up on this email", text: $title)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .padding(.horizontal, MXSpace.m)
                        .frame(minHeight: MXHit.min)
                        .background(theme.inkFill)
                        .overlay(
                            RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                                .strokeBorder(theme.inputBorder, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
                }

                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    Text("WHEN")
                        .mxFont(.eyebrow)
                        .foregroundStyle(theme.text3)
                    TextField("tomorrow 9am", text: $duePhrase)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .padding(.horizontal, MXSpace.m)
                        .frame(minHeight: MXHit.min)
                        .background(theme.inkFill)
                        .overlay(
                            RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                                .strokeBorder(theme.inputBorder, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
                }

                MXPrimaryButton("Add to To do", fullWidth: true) {
                    Task {
                        isSaving = true
                        let cleanTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
                        let cleanDue = duePhrase.trimmingCharacters(in: .whitespacesAndNewlines)
                        if !store.isSampleMode {
                            _ = try? await store.api.createTodo(
                                messageID: messageID,
                                title: cleanTitle.isEmpty ? suggestedTitle : cleanTitle,
                                due: cleanDue.isEmpty ? nil : cleanDue
                            )
                            await store.refreshSecondaryModes()
                        }
                        store.showToast(UndoToastState(message: "Added to To do: \(cleanTitle)", glyphName: "checklist", canUndo: false))
                        isSaving = false
                        dismiss()
                    }
                }
                .disabled(isSaving || title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .padding(.top, MXSpace.s)

                Spacer()
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.l)
            .background(theme.inkOverlay.ignoresSafeArea())
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(theme.text2)
                }
            }
        }
        .presentationDetents([.medium])
    }
}

public struct SyncStatusSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    public init() {}

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.l) {
                    VStack(alignment: .leading, spacing: MXSpace.xs) {
                        Text("SERVER")
                            .mxFont(.eyebrow)
                            .foregroundStyle(theme.text3)
                        Text(store.credentials?.serverURL ?? "Not connected")
                            .mxFont(.meta)
                            .foregroundStyle(theme.text1)
                        if store.pendingOutboxCount > 0 {
                            Text("\(store.pendingOutboxCount) queued offline changes waiting to sync.")
                                .mxFont(.meta)
                                .foregroundStyle(theme.pending)
                        }
                    }

                    MXHairline()

                    VStack(alignment: .leading, spacing: MXSpace.s) {
                        Text("ACCOUNTS")
                            .mxFont(.eyebrow)
                            .foregroundStyle(theme.text3)
                        ForEach(store.freshness?.accounts ?? []) { acc in
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(acc.account_name)
                                        .mxFont(.bodyStrong)
                                        .foregroundStyle(theme.text1)
                                    Text(acc.label)
                                        .mxFont(.meta)
                                        .foregroundStyle(theme.text2)
                                }
                                Spacer()
                                Text(acc.health)
                                    .mxFont(.meta)
                                    .foregroundStyle(acc.health == "failing" ? theme.danger : theme.ok)
                            }
                            .padding(.vertical, MXSpace.xs)
                        }
                    }

                    MXSecondaryButton("Sync now", fullWidth: true) {
                        Task {
                            await store.triggerServerSync()
                            dismiss()
                        }
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.l)
            }
            .background(theme.inkOverlay.ignoresSafeArea())
            .mxInlineTitle("Freshness")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(theme.signal)
                }
            }
        }
        .presentationDetents([.medium])
    }
}
