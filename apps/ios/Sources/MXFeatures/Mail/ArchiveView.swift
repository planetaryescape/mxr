import SwiftUI

public struct ArchiveView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: () -> Void
    private let showsAccountMenu: Bool

    @State private var tab: ArchiveTab = .records
    @State private var kind: String?
    @State private var kindLedger: MxrRecordLedgerData?
    @State private var query = ""
    @State private var askedQuery: String?
    @State private var answer: MxrRecordAnswerData?
    @State private var localMatches: [MxrRecordItem]?
    @State private var isAsking = false
    @State private var askError: String?
    @State private var isLoading = false
    @State private var loadError: String?
    @State private var swipeCoordinator = MXSwipeCoordinator()
    @FocusState private var askFocused: Bool

    enum ArchiveTab: Hashable {
        case records
        case subscriptions
    }

    private struct KindOption: Hashable, Sendable {
        let key: String?
        let title: String
    }

    private static let kinds: [KindOption] = [
        KindOption(key: nil, title: "All"),
        KindOption(key: "invoice", title: "Invoices"),
        KindOption(key: "receipt", title: "Receipts"),
        KindOption(key: "order", title: "Orders"),
        KindOption(key: "booking", title: "Bookings"),
        KindOption(key: "bill", title: "Bills"),
        KindOption(key: "document", title: "Documents")
    ]

    public init(
        onNavigate: @escaping (AppRoute) -> Void,
        onManageAccounts: @escaping () -> Void = {},
        showsAccountMenu: Bool = true
    ) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
        self.showsAccountMenu = showsAccountMenu
    }

    private var ledger: MxrRecordLedgerData? {
        if kind != nil, !store.isSampleMode { return kindLedger }
        return store.recordsData
    }

    private var records: [MxrRecordItem] {
        let all = ledger?.records ?? []
        guard let kind else { return all }
        return all.filter { $0.kind == kind }
    }

    private var headerDetail: String? {
        guard let total = store.recordsData?.total else { return nil }
        return MailText.plural(Int(total), "record")
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: []) {
                ModeRootHeader("Archive", detail: headerDetail)
                askBox
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.s)

                if askedQuery != nil {
                    answerSection
                }

                MXSegmentedControl(
                    selection: $tab,
                    segments: [
                        MXSegment(ArchiveTab.records, title: "Records"),
                        MXSegment(ArchiveTab.subscriptions, title: "Subscriptions")
                    ]
                )
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.l)

                switch tab {
                case .records:
                    kindChips
                    recordsLedger
                case .subscriptions:
                    subscriptionsList
                }
            }
            .padding(.bottom, 140)
        }
        .environment(swipeCoordinator)
        .scrollDismissesKeyboard(.interactively)
        .background(theme.inkDesk.ignoresSafeArea())
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if showsAccountMenu {
                ToolbarItem(placement: .topBarLeading) {
                    AccountMenuButton(onManageAccounts: onManageAccounts)
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                RootSearchButton()
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .refreshable { await refresh() }
        .task {
            if store.recordsData == nil || store.subscriptionsData == nil { await refresh() }
        }
        .task(id: kind) {
            await loadKind()
        }
    }

    private var askBox: some View {
        HStack(spacing: MXSpace.s) {
            MXIcon(.search, size: .row)
                .foregroundStyle(theme.text3)
            TextField("What are you looking for?", text: $query)
                .mxFont(.heading)
                .foregroundStyle(theme.text1)
                .submitLabel(.search)
                .focused($askFocused)
                .onSubmit { Task { await ask() } }
            if !query.isEmpty || askedQuery != nil {
                Button {
                    clearAsk()
                } label: {
                    MXIcon(.close, size: .meta)
                        .foregroundStyle(theme.text3)
                        .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear")
            }
        }
        .padding(.leading, MXSpace.m)
        .frame(minHeight: 52)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                .fill(theme.inkFill)
        )
    }

    @ViewBuilder
    private var answerSection: some View {
        VStack(alignment: .leading, spacing: 0) {
            if isAsking {
                HStack(spacing: MXSpace.s) {
                    ProgressView().tint(theme.text3)
                    Text("Looking through your records")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.l)
            } else if let askError {
                Text(askError)
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.l)
            } else if let answer {
                serverAnswer(answer)
            } else if let localMatches {
                localAnswer(localMatches)
            }
        }
    }

    private func serverAnswer(_ answer: MxrRecordAnswerData) -> some View {
        let cited = ([answer.answer?.record].compactMap { $0 } + answer.also)
        var seen = Set<String>()
        let unique = cited.filter { seen.insert($0.id).inserted }
        return VStack(alignment: .leading, spacing: 0) {
            if let card = answer.answer {
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    if answer.mode == "answer" {
                        MXModelMark(.local)
                    }
                    Text("\(card.label): \(card.value)")
                        .mxFont(.reading)
                        .foregroundStyle(theme.text1)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                    Button {
                        copy(card.copy, label: card.label)
                    } label: {
                        Label("Copy \(card.label.lowercased())", systemImage: MXGlyph.copy.systemName)
                            .mxFont(.control)
                    }
                    .buttonStyle(.mxQuiet)
                    .padding(.leading, -MXSpace.s)
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.l)
            } else {
                Text(unique.isEmpty ? "No records match \"\(answer.query)\"." : "\(MailText.plural(Int(answer.matching), "record")) match.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.l)
            }
            ForEach(unique) { record in
                recordRow(record, isLit: record.id == answer.answer?.record.id)
            }
            MXHairline(strong: true)
                .padding(.top, MXSpace.s)
        }
    }

    private func localAnswer(_ matches: [MxrRecordItem]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(matches.isEmpty ? "No records match \"\(askedQuery ?? query)\"." : "\(MailText.plural(matches.count, "record")) match.")
                .mxFont(.body)
                .foregroundStyle(theme.text2)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.l)
            ForEach(Array(matches.enumerated()), id: \.element.id) { offset, record in
                recordRow(record, isLit: offset == 0)
            }
            MXHairline(strong: true)
                .padding(.top, MXSpace.s)
        }
    }

    private var kindChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: MXSpace.s) {
                ForEach(Self.kinds, id: \.self) { option in
                    MXFilterChip(option.title, isOn: kind == option.key) {
                        kind = option.key
                    }
                }
            }
            .padding(.horizontal, MXSpace.pageX)
        }
        .padding(.top, MXSpace.s)
    }

    @ViewBuilder
    private var recordsLedger: some View {
        let months = groupedMonths()
        if records.isEmpty {
            if isLoading && ledger == nil {
                MXSkeletonList(isLoading: true, rowCount: 6, hasLead: true) { EmptyView() }
            } else if let loadError, ledger == nil {
                MXErrorState(
                    title: "Archive did not load.",
                    stillWorks: "Search still finds your receipts and invoices.",
                    fixTitle: "Try again",
                    onFix: { Task { await refresh() } },
                    details: loadError
                )
            } else if kind != nil {
                MXEmptyState(
                    title: "No \(Self.kinds.first { $0.key == kind }?.title.lowercased() ?? "records") yet.",
                    next: "Try All, or ask for what you need."
                )
            } else {
                MXEmptyState(
                    title: "No records yet.",
                    next: ledger?.empty_state ?? "Receipts, invoices and bookings appear here as they arrive."
                )
            }
        } else {
            ForEach(months, id: \.key) { month in
                MXSectionHeader(month.title, detail: month.detail)
                ForEach(month.records) { record in
                    recordRow(record, isLit: store.litRowID == record.id)
                    MXHairline()
                        .padding(.leading, MXSpace.rowX + MXSpace.leadWAmount + MXSpace.leadGap)
                }
            }
        }
    }

    private func recordRow(_ record: MxrRecordItem, isLit: Bool) -> some View {
        let trailing: MXSwipeEdge? = record.thread_id.map { threadID in
            MXSwipeEdge(short: MXSwipeAction(id: "open-email", title: "Open email", glyph: .inbox, tone: .neutral, removesRow: false) {
                onNavigate(.thread(threadID: threadID))
            })
        }
        return MXSwipeRow(id: record.id, trailing: trailing) {
            Button {
                store.litRowID = record.id
                onNavigate(.record(recordID: record.id))
            } label: {
                MXRow(
                    primary: record.issuer ?? record.title ?? record.kind_label,
                    secondary: secondaryLine(record),
                    isLit: isLit,
                    leadWidth: MXSpace.leadWAmount,
                    leadAlignment: .trailing,
                    accessibilityLabel: accessibilityText(record)
                ) {
                    Text(record.amount?.display ?? "")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                } trail: {
                    if let date = record.date {
                        MXRowTime(MXDate.compact(date))
                    }
                }
            }
            .buttonStyle(.mxRow)
            .contextMenu {
                MXSwipeActionButtons(leading: nil, trailing: trailing)
            }
        }
    }

    private func secondaryLine(_ record: MxrRecordItem) -> String {
        var parts: [String] = []
        if let title = record.title, !title.isEmpty, title != record.issuer {
            parts.append(title)
        } else {
            parts.append(record.kind_label)
        }
        if let stage = record.stage_line, !stage.isEmpty {
            parts.append(stage)
        } else if let detail = record.detail_line, !detail.isEmpty {
            parts.append(detail)
        } else if let date = record.date {
            parts.append(MXDate.compact(date))
        }
        return parts.joined(separator: " · ")
    }

    private func accessibilityText(_ record: MxrRecordItem) -> String {
        [record.amount?.display, record.issuer, secondaryLine(record)]
            .compactMap { $0 }
            .filter { !$0.isEmpty }
            .joined(separator: ". ")
    }

    private struct MonthGroup {
        let key: String
        let title: String
        let detail: String
        let records: [MxrRecordItem]
    }

    private func groupedMonths() -> [MonthGroup] {
        let calendar = Calendar.current
        var order: [String] = []
        var buckets: [String: [MxrRecordItem]] = [:]
        for record in records {
            let key: String
            if let date = record.date {
                let parts = calendar.dateComponents([.year, .month], from: date)
                let month = parts.month ?? 0
                key = "\(parts.year ?? 0)-\(month < 10 ? "0" : "")\(month)"
            } else {
                key = "undated"
            }
            if buckets[key] == nil { order.append(key) }
            buckets[key, default: []].append(record)
        }
        let serverMonths = Dictionary(uniqueKeysWithValues: (ledger?.months ?? []).map { ($0.month, $0) })
        let filtered = kind != nil
        return order.map { key in
            let items = buckets[key] ?? []
            let server = filtered ? nil : serverMonths[key]
            let title = server?.label ?? monthLabel(key, sample: items.first?.date)
            let count = server.map { Int($0.count) } ?? items.count
            let totals = server.map { $0.totals.map(\.display) } ?? localTotals(items)
            let detail = ([String(count)] + totals).joined(separator: " · ")
            return MonthGroup(key: key, title: title.uppercased(), detail: detail, records: items)
        }
    }

    private func monthLabel(_ key: String, sample: Date?) -> String {
        guard let sample else { return "Undated" }
        return sample.formatted(.dateTime.month(.wide).year())
    }

    private func localTotals(_ items: [MxrRecordItem]) -> [String] {
        var sums: [String: Int64] = [:]
        var order: [String] = []
        for record in items {
            guard let amount = record.amount else { continue }
            if sums[amount.currency] == nil { order.append(amount.currency) }
            sums[amount.currency, default: 0] += amount.minor
        }
        return order.map { currency in
            let minor = sums[currency] ?? 0
            let value = Decimal(minor) / 100
            return value.formatted(.currency(code: currency))
        }
    }

    @ViewBuilder
    private var subscriptionsList: some View {
        let subs = store.subscriptionsData?.subscriptions ?? []
        if subs.isEmpty {
            if isLoading && store.subscriptionsData == nil {
                MXSkeletonList(isLoading: true, rowCount: 5, hasLead: false) { EmptyView() }
            } else {
                MXEmptyState(
                    title: "No subscriptions found.",
                    next: store.subscriptionsData?.empty_state ?? "Charges that repeat show here once two of them arrive."
                )
            }
        } else {
            let now = Date()
            let soon = now.addingTimeInterval(7 * 86_400)
            let changed = subs.filter { !$0.price_changes.isEmpty && $0.status == "active" }
            let renewing = subs.filter { sub in
                guard sub.status == "active", sub.price_changes.isEmpty, let next = sub.next_expected else { return false }
                return next >= now && next <= soon
            }
            let renewingIDs = Set(renewing.map(\.id))
            let active = subs.filter { $0.status == "active" && $0.price_changes.isEmpty && !renewingIDs.contains($0.id) }
            let ended = subs.filter { $0.status != "active" }

            if !changed.isEmpty {
                MXSectionHeader("PRICE CHANGED", count: changed.count, tone: .cue)
                ForEach(changed) { subscriptionRow($0) }
            }
            if !renewing.isEmpty {
                MXSectionHeader("RENEWING SOON", count: renewing.count)
                ForEach(renewing) { subscriptionRow($0) }
            }
            if !active.isEmpty {
                MXSectionHeader("ACTIVE", count: active.count)
                ForEach(active) { subscriptionRow($0) }
            }
            if !ended.isEmpty {
                MXSectionHeader("ENDED", count: ended.count)
                ForEach(ended) { subscriptionRow($0) }
            }
        }
    }

    private func subscriptionRow(_ sub: MxrRecordSubscription) -> some View {
        let price = sub.amount.map { "\($0.display) / \(cadenceNoun(sub))" } ?? sub.cadence_label
        let yearly = sub.yearly_cost.map { "\($0.display) a year" }
        let secondary = [price, yearly].compactMap { $0 }.joined(separator: " · ")
        return Button {
            store.litRowID = sub.id
            onNavigate(.record(recordID: sub.record_id))
        } label: {
            MXRow(
                primary: sub.title.isEmpty ? sub.issuer : sub.title,
                secondary: secondary,
                isLit: store.litRowID == sub.id,
                trail: {
                    subscriptionTrail(sub)
                }
            )
        }
        .buttonStyle(.mxRow)
    }

    @ViewBuilder
    private func subscriptionTrail(_ sub: MxrRecordSubscription) -> some View {
        VStack(alignment: .trailing, spacing: MXSpace.xxs) {
            if let change = sub.price_changes.last {
                Text(change.label.isEmpty ? "was \(change.from.display)" : change.label)
                    .mxFont(.meta)
                    .foregroundStyle(theme.cue)
            }
            if let next = sub.next_expected, sub.status == "active" {
                MXRowTime(MXDate.compact(next))
            } else if sub.status != "active" {
                MXRowTime(sub.status_reason.isEmpty ? sub.status.capitalized : sub.status_reason)
            }
        }
    }

    private func cadenceNoun(_ sub: MxrRecordSubscription) -> String {
        switch sub.cadence {
        case "monthly": "month"
        case "yearly", "annual", "annually": "year"
        case "weekly": "week"
        case "quarterly": "quarter"
        default: sub.cadence_label
        }
    }

    private func copy(_ value: String, label: String) {
        UIPasteboard.general.string = value
        MXHaptics.shared.codeCopied()
        store.showToast(UndoToastState(message: "Copied \(label.lowercased())", glyphName: MXGlyph.copy.systemName, canUndo: false))
    }

    private func clearAsk() {
        query = ""
        askedQuery = nil
        answer = nil
        localMatches = nil
        askError = nil
        askFocused = false
    }

    private func ask() async {
        let text = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        askedQuery = text
        answer = nil
        localMatches = nil
        askError = nil
        if store.isSampleMode || store.isOffline || !store.hasCapability("mail_ai") {
            localMatches = searchLocally(text)
            return
        }
        isAsking = true
        defer { isAsking = false }
        do {
            let result = try await store.api.askRecords(query: text, accountID: store.selectedAccountID)
            guard askedQuery == text else { return }
            answer = result
        } catch {
            guard askedQuery == text else { return }
            localMatches = searchLocally(text)
        }
    }

    private func searchLocally(_ text: String) -> [MxrRecordItem] {
        let words = text.lowercased().split(whereSeparator: { $0.isWhitespace }).map(String.init)
        guard !words.isEmpty else { return [] }
        let source = store.recordsData?.records ?? []
        return source.filter { record in
            let haystack = ([record.issuer, record.title, record.reference, record.kind_label, record.amount?.display, record.detail_line, record.stage_line]
                .compactMap { $0 } + record.fields.map(\.value))
                .joined(separator: " ")
                .lowercased()
            return words.allSatisfy { haystack.contains($0) }
        }
    }

    private func refresh() async {
        guard let creds = store.credentials, !creds.isSampleMode else { return }
        isLoading = true
        defer { isLoading = false }
        do {
            let fresh = try await store.api.fetchRecords(accountID: store.selectedAccountID)
            store.recordsData = fresh
            loadError = nil
            await store.cache.saveSnapshot(fresh, key: "records", namespace: creds.cacheNamespace)
        } catch {
            loadError = error.localizedDescription
        }
        if let subs = try? await store.api.fetchRecordSubscriptions(accountID: store.selectedAccountID) {
            store.subscriptionsData = subs
        }
        await loadKind()
    }

    private func loadKind() async {
        guard let kind, !store.isSampleMode else {
            kindLedger = nil
            return
        }
        do {
            let fetched = try await store.api.fetchRecords(accountID: store.selectedAccountID, kind: kind)
            guard self.kind == kind else { return }
            kindLedger = fetched
        } catch {
            guard self.kind == kind else { return }
            kindLedger = store.recordsData
        }
    }
}
