import SwiftUI

struct CadenceDashboardView: View {
    private struct Key: Hashable {
        let accountID: String?
        let refresh: Int
        let version: Int
    }

    let refresh: Int

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var email = ""
    @State private var expected = ""
    @State private var version = 0
    @State private var isSaving = false
    @State private var sampleWatchlist = SampleMailboxProvider.cadenceWatchlist()
    @State private var permission: MxrPermissionRequired?

    private var key: Key { Key(accountID: store.selectedAccountID, refresh: refresh, version: version) }

    var body: some View {
        MXSectionHeader("Overdue")
        AnalyticsNote("Watched contacts quiet for longer than usual. Tap one to search their mail.")
        AnalyticsLoader(
            place: "Cadence",
            key: key,
            load: { [accountID = store.selectedAccountID] store in try await store.api.fetchCadenceDrift(accountID: accountID) },
            sample: { SampleMailboxProvider.cadenceDrift() }
        ) { rows in
            if rows.isEmpty {
                MXEmptyState(
                    title: "Nobody is overdue.",
                    next: "Watch a contact to be told when they go quiet for longer than usual."
                )
            } else {
                AnalyticsBarChart(
                    title: "Days overdue",
                    bars: rows.map {
                        AnalyticsBar(
                            id: $0.email,
                            label: AnalyticsText.name($0.display_name, email: $0.email),
                            value: max($0.drift_days, 0),
                            display: "\(ModeCount.days($0.drift_days)) late"
                        )
                    }
                )
                ForEach(rows) { row in
                    AnalyticsRow(
                        title: AnalyticsText.name(row.display_name, email: row.email),
                        meta: ModeText.joined([
                            row.email,
                            "usually every \(ModeCount.days(row.expected_days))",
                            "last \(row.last_contact_at.map { MXDate.compact($0) } ?? "never")"
                        ]),
                        aside: "\(ModeCount.days(row.drift_days)) late",
                        asideTone: .cue,
                        identifier: "analytics.cadence.\(row.email)"
                    ) {
                        ModeFeedback.openSearch(store, query: AnalyticsText.drillFrom(row.email))
                    }
                }
            }
        }

        MXSectionHeader("Watchlist")
        watchForm
        AnalyticsNote("Leave days empty to learn the rhythm from past mail.")
        AnalyticsLoader(
            place: "Watchlist",
            key: key,
            rows: 3,
            load: { [accountID = store.selectedAccountID] store in try await store.api.fetchCadenceWatchlist(accountID: accountID) },
            sample: { sampleWatchlist }
        ) { entries in
            if entries.isEmpty {
                AnalyticsNote("No watched contacts yet.")
            } else {
                ForEach(entries) { entry in watchRow(entry) }
            }
        }
    }

    private var watchForm: some View {
        HStack(spacing: MXSpace.s) {
            TextField("person@example.com", text: $email)
                .keyboardType(.emailAddress)
                .textContentType(.emailAddress)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityLabel("Contact email to watch")
                .accessibilityIdentifier("analytics.cadence.email")
            TextField("days", text: $expected)
                .keyboardType(.numberPad)
                .frame(width: 56)
                .accessibilityLabel("Expected days between messages, optional")
                .accessibilityIdentifier("analytics.cadence.days")
            Button("Watch") {
                guard canTriage() else { return }
                Task { await watch() }
            }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
                .disabled(trimmedEmail.isEmpty || isSaving)
                .accessibilityIdentifier("analytics.cadence.watch")
        }
        .mxFont(.body)
        .padding(.leading, MXSpace.m)
        .frame(minHeight: MXHit.min)
        .background(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous).fill(theme.inkLamp))
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .permissionSheet($permission)
    }

    private var trimmedEmail: String { email.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func watchRow(_ entry: MxrCadenceWatchEntry) -> some View {
        HStack(spacing: MXSpace.s) {
            AnalyticsRow(
                title: entry.email,
                meta: ModeText.joined([
                    entry.expected_days.map { "every \(ModeCount.days($0))" } ?? "learned rhythm",
                    "added \(MXDate.compact(entry.added_at))",
                    entry.note
                ]),
                aside: nil
            )
            Button("Unwatch") {
                guard canTriage() else { return }
                Task { await unwatch(entry) }
            }
                .buttonStyle(MXQuietButtonStyle(tone: .secondary))
                .disabled(isSaving)
                .accessibilityLabel("Stop watching \(entry.email)")
                .accessibilityIdentifier("analytics.cadence.unwatch.\(entry.email)")
                .padding(.trailing, MXSpace.pageX)
        }
    }

    private func watch() async {
        let target = trimmedEmail
        guard !target.isEmpty else { return }
        let days = Double(expected.trimmingCharacters(in: .whitespaces)).flatMap { $0 > 0 ? $0 : nil }
        if store.isSampleMode {
            sampleWatchlist.removeAll { $0.email == target }
            sampleWatchlist.insert(
                MxrCadenceWatchEntry(account_id: store.selectedAccountID ?? "sample", email: target, expected_days: days, note: nil, added_at: .now),
                at: 0
            )
            email = ""
            expected = ""
            version += 1
            ModeFeedback.done(store, "Watching \(target)", glyph: .check)
            return
        }
        isSaving = true
        defer { isSaving = false }
        do {
            try await store.api.watchCadence(accountID: store.selectedAccountID, email: target, expectedDays: days)
            email = ""
            expected = ""
            version += 1
            ModeFeedback.done(store, "Watching \(target)", glyph: .check)
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
            } else {
                ModeFeedback.failed(store, "Could not watch \(target).")
            }
        }
    }

    private func canTriage() -> Bool {
        guard store.hasCapability(MxrRemoteCapability.triage) else {
            permission = store.permissionNeeded(MxrRemoteCapability.triage)
            return false
        }
        return true
    }

    private func unwatch(_ entry: MxrCadenceWatchEntry) async {
        if store.isSampleMode {
            sampleWatchlist.removeAll { $0.id == entry.id }
            version += 1
            ModeFeedback.done(store, "Stopped watching \(entry.email)", glyph: .close)
            return
        }
        isSaving = true
        defer { isSaving = false }
        let store = store
        let accountID = entry.account_id
        do {
            try await store.api.unwatchCadence(accountID: accountID, email: entry.email)
            version += 1
            let reload = $version
            ModeFeedback.done(store, "Stopped watching \(entry.email)", glyph: .close) {
                do {
                    try await store.api.watchCadence(accountID: accountID, email: entry.email, expectedDays: entry.expected_days)
                    reload.wrappedValue += 1
                } catch {
                    ModeFeedback.failed(store, error, "Could not watch \(entry.email) again.")
                }
            }
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
            } else {
                ModeFeedback.failed(store, "Could not stop watching \(entry.email).")
            }
        }
    }
}

struct SubscriptionsDashboardView: View {
    enum Sort: String, Hashable {
        case lowOpen = "low-open"
        case volume
        case recent
    }

    private struct Key: Hashable {
        let accountID: String?
        let refresh: Int
    }

    let refresh: Int

    @Environment(AppStore.self) private var store
    @State private var sort: Sort = .lowOpen
    @State private var confirm: MxrSenderSubscription?
    @State private var isUnsubscribing = false
    @State private var hidden = ModeHiddenRows()
    @State private var permission: MxrPermissionRequired?

    var body: some View {
        MXSegmentedControl(selection: $sort, segments: [
            MXSegment(.lowOpen, title: "Least opened"),
            MXSegment(.volume, title: "Volume"),
            MXSegment(.recent, title: "Recent")
        ])
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityIdentifier("analytics.subscriptions.sort")
        AnalyticsNote("Bulk senders ranked by how rarely you open them. Tap one to search its mail.")
        AnalyticsLoader(
            place: "Subscriptions",
            key: Key(accountID: store.selectedAccountID, refresh: refresh),
            load: { [accountID = store.selectedAccountID] store in try await store.api.fetchSenderSubscriptions(accountID: accountID) },
            sample: { SampleMailboxProvider.senderSubscriptions() }
        ) { all in
            let rows = Self.sorted(all.filter { !hidden.contains($0.id) }, by: sort)
            if rows.isEmpty {
                MXEmptyState(title: "No subscriptions found.", next: "Mailing-list senders appear here once they have synced.")
            } else {
                MXSectionHeader("Newsletters", count: rows.count)
                AnalyticsBarChart(
                    title: "Messages per sender",
                    bars: rows.map {
                        AnalyticsBar(
                            id: $0.id,
                            label: $0.displayName,
                            value: Double($0.message_count),
                            display: ["\($0.message_count)", Self.openedText($0)].compactMap { $0 }.joined(separator: " · ")
                        )
                    }
                )
                ForEach(rows) { row in subscriptionRow(row) }
            }
        }
        .sheet(item: $confirm) { row in
            MXProofSheet(
                title: "Unsubscribe from \(row.displayName)?",
                explanation: "mxr uses the newest message's unsubscribe method. That may send a request for you or open the sender's page.",
                items: [
                    MXProofItem(
                        id: row.id,
                        primary: row.displayName,
                        secondary: AnalyticsText.subject(row.latest_subject),
                        trailing: ModeCount.plural(row.message_count, "message")
                    )
                ],
                applyTitle: "Unsubscribe",
                isApplying: isUnsubscribing,
                onApply: { Task { await unsubscribe(row) } },
                onCancel: { confirm = nil }
            )
        }
        .permissionSheet($permission)
    }

    nonisolated static func sorted(_ rows: [MxrSenderSubscription], by sort: Sort) -> [MxrSenderSubscription] {
        rows.sorted { a, b in
            switch sort {
            case .volume:
                return a.message_count > b.message_count
            case .recent:
                return a.latest_date > b.latest_date
            case .lowOpen:
                switch (a.openRate, b.openRate) {
                case let (left?, right?) where left != right:
                    return left < right
                case (nil, .some):
                    return false
                case (.some, nil):
                    return true
                default:
                    if a.archived_unread_count != b.archived_unread_count {
                        return (a.archived_unread_count ?? 0) > (b.archived_unread_count ?? 0)
                    }
                    return a.message_count > b.message_count
                }
            }
        }
    }

    nonisolated static func openedText(_ row: MxrSenderSubscription) -> String? {
        row.openRate.map { "\(AnalyticsText.percent($0)) opened" }
    }

    private func subscriptionRow(_ row: MxrSenderSubscription) -> some View {
        AnalyticsRow(
            title: row.displayName,
            meta: ModeText.joined([
                ModeCount.plural(row.message_count, "message"),
                Self.openedText(row),
                row.latest_subject
            ]),
            aside: MXDate.compact(row.latest_date),
            identifier: "analytics.subscription.\(row.sender_email)"
        ) {
            ModeFeedback.openSearch(store, query: AnalyticsText.drillFrom(row.sender_email))
        }
        .contextMenu {
            Button {
                ModeFeedback.openSearch(store, query: AnalyticsText.drillFrom(row.sender_email))
            } label: {
                Label("Search mail", systemImage: MXGlyph.search.systemName)
            }
            if store.hasCapability("mail_triage") {
                Button(role: .destructive) {
                    confirm = row
                } label: {
                    Label("Unsubscribe", systemImage: MXGlyph.unsubscribe.systemName)
                }
            }
        }
    }

    private func unsubscribe(_ row: MxrSenderSubscription) async {
        if store.isSampleMode {
            confirm = nil
            hidden.hide(row.id)
            ModeFeedback.done(store, "Sample mail: no request was sent to \(row.displayName).", glyph: .unsubscribe)
            return
        }
        isUnsubscribing = true
        defer { isUnsubscribing = false }
        do {
            try await store.api.unsubscribe(messageID: row.latest_message_id)
            confirm = nil
            hidden.hide(row.id)
            ModeFeedback.done(store, "Unsubscribe requested for \(row.displayName)", glyph: .unsubscribe)
        } catch {
            if let needed = MxrPermissionRequired.from(error) {
                confirm = nil
                permission = needed
            } else {
                ModeFeedback.failed(store, "Could not unsubscribe from \(row.displayName).")
            }
        }
    }
}

struct SearchGroupsDashboardView: View {
    enum GroupBy: String, Hashable {
        case from
        case list
        case category
    }

    private struct Key: Hashable {
        let query: String
        let groupBy: GroupBy
        let accountID: String?
        let refresh: Int
    }

    let refresh: Int

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var draft = "is:unread"
    @State private var query = "is:unread"
    @State private var groupBy: GroupBy = .from

    var body: some View {
        MXSegmentedControl(selection: $groupBy, segments: [
            MXSegment(.from, title: "Sender"),
            MXSegment(.list, title: "List"),
            MXSegment(.category, title: "Category")
        ])
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityIdentifier("analytics.groups.by")
        HStack(spacing: MXSpace.s) {
            MXIcon(.search, size: .row)
                .foregroundStyle(theme.text3)
            TextField("older_than:1y has:attachment", text: $draft)
                .mxFont(.body)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                .onSubmit { query = draft.trimmingCharacters(in: .whitespaces) }
                .accessibilityLabel("Search to group")
                .accessibilityIdentifier("analytics.groups.query")
            Button("Group") { query = draft.trimmingCharacters(in: .whitespaces) }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
                .disabled(draft.trimmingCharacters(in: .whitespaces).isEmpty)
                .accessibilityIdentifier("analytics.groups.submit")
        }
        .padding(.leading, MXSpace.m)
        .frame(minHeight: MXHit.min)
        .background(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous).fill(theme.inkLamp))
        .padding(.horizontal, MXSpace.pageX)
        .padding(.bottom, MXSpace.s)
        AnalyticsNote("Any search works. Tap a group to open its messages as a search.")
        if query.isEmpty {
            MXEmptyState(title: "Type a search to group.", next: "For example is:unread or older_than:1y.")
        } else {
            AnalyticsLoader(
                place: "Search groups",
                key: Key(query: query, groupBy: groupBy, accountID: store.selectedAccountID, refresh: refresh),
                load: { [query, groupBy, accountID = store.selectedAccountID] store in
                    try await store.api.fetchSearchGroups(query: query, groupBy: groupBy.rawValue, accountID: accountID)
                },
                sample: { SampleMailboxProvider.searchGroups() }
            ) { result in
                if result.groups.isEmpty {
                    MXEmptyState(title: "No matches.", next: "Try a broader search, or group by another field.")
                } else {
                    MXSectionHeader(
                        "\(ModeCount.plural(result.total, "message")) in \(ModeCount.plural(result.groups.count, "group"))"
                    )
                    AnalyticsBarChart(
                        title: "Messages per group",
                        bars: result.groups.map {
                            AnalyticsBar(id: $0.key, label: label($0), value: Double($0.count), display: ModeCount.plural($0.count, "message"))
                        }
                    )
                    ForEach(result.groups) { group in
                        AnalyticsRow(
                            title: label(group),
                            meta: group.unread > 0 ? "\(group.unread) unread" : nil,
                            aside: ModeCount.plural(group.count, "message"),
                            identifier: "analytics.group.\(group.key)"
                        ) {
                            ModeFeedback.openSearch(store, query: Self.drillQuery(query, groupBy: groupBy, key: group.key))
                        }
                    }
                }
            }
        }
    }

    private func label(_ group: MxrSearchGroup) -> String {
        group.label.isEmpty ? group.key : group.label
    }

    nonisolated static func drillQuery(_ query: String, groupBy: GroupBy, key: String) -> String {
        "\(query) \(groupBy.rawValue):\(ModeFeedback.searchValue(key))".trimmingCharacters(in: .whitespaces)
    }
}
