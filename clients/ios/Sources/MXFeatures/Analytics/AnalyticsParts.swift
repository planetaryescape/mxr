import Charts
import SwiftUI

enum AnalyticsDashboard: String, CaseIterable, Identifiable, Hashable {
    case storage
    case stale
    case contacts
    case cadence
    case responseTime = "response-time"
    case subscriptions
    case searchGroups = "search-groups"
    case wrapped

    var id: String { rawValue }

    var title: String {
        switch self {
        case .storage: "Storage"
        case .stale: "Stale"
        case .contacts: "Contacts"
        case .cadence: "Cadence"
        case .responseTime: "Response time"
        case .subscriptions: "Subscriptions"
        case .searchGroups: "Search groups"
        case .wrapped: "Wrapped"
        }
    }

    var summary: String {
        switch self {
        case .storage: "What takes up space, and who sent it."
        case .stale: "Conversations waiting on a reply."
        case .contacts: "Lopsided and fading relationships."
        case .cadence: "Watched contacts who have gone quiet."
        case .responseTime: "How fast replies come and go."
        case .subscriptions: "Newsletters and how much you read them."
        case .searchGroups: "Any search, counted by sender, list or category."
        case .wrapped: "Your mail over a period, in one page."
        }
    }

    var isRanged: Bool {
        switch self {
        case .storage, .stale, .responseTime, .wrapped: true
        case .contacts, .cadence, .subscriptions, .searchGroups: false
        }
    }

    var glyph: MXGlyph {
        switch self {
        case .storage: .archive
        case .stale: .snooze
        case .contacts: .messages
        case .cadence: .calendar
        case .responseTime: .activity
        case .subscriptions: .unsubscribe
        case .searchGroups: .search
        case .wrapped: .analytics
        }
    }
}

enum AnalyticsRange: String, CaseIterable, Hashable {
    case week = "7d"
    case month = "30d"
    case quarter = "90d"
    case year = "1y"

    var days: Int {
        switch self {
        case .week: 7
        case .month: 30
        case .quarter: 90
        case .year: 365
        }
    }

    var title: String {
        switch self {
        case .week: "7 days"
        case .month: "30 days"
        case .quarter: "90 days"
        case .year: "1 year"
        }
    }
}

struct AnalyticsBar: Identifiable, Hashable {
    let id: String
    let label: String
    let value: Double
    let display: String
}

struct AnalyticsBarChart: View {
    let title: String
    let bars: [AnalyticsBar]
    var limit = 8

    @Environment(\.mxTheme) private var theme

    private var shown: [AnalyticsBar] { Array(bars.prefix(limit)) }

    private var labels: [String: String] {
        Dictionary(shown.map { ($0.id, $0.label) }, uniquingKeysWith: { first, _ in first })
    }

    var body: some View {
        let top = max(shown.map(\.value).max() ?? 1, 1)
        Chart(shown) { bar in
            BarMark(
                x: .value("Amount", bar.value),
                y: .value("Item", bar.id)
            )
            .foregroundStyle(theme.signal)
            .cornerRadius(3)
            .annotation(position: .trailing, alignment: .leading, spacing: MXSpace.xs) {
                Text(bar.display)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .lineLimit(1)
            }
            .accessibilityLabel(bar.label)
            .accessibilityValue(bar.display)
        }
        .chartXScale(domain: 0...(top * 1.35))
        .chartXAxis(.hidden)
        .chartYAxis {
            AxisMarks(position: .leading) { value in
                AxisValueLabel {
                    if let id = value.as(String.self) {
                        Text(labels[id] ?? id)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .frame(maxWidth: 132, alignment: .leading)
                    }
                }
            }
        }
        .frame(height: CGFloat(shown.count) * 30 + 8)
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityLabel(title)
    }
}

struct AnalyticsColumnChart: View {
    let title: String
    let bars: [AnalyticsBar]

    @Environment(\.mxTheme) private var theme

    var body: some View {
        Chart(bars) { bar in
            BarMark(
                x: .value("Item", bar.label),
                y: .value("Amount", bar.value)
            )
            .foregroundStyle(theme.signal)
            .cornerRadius(3)
            .accessibilityLabel(bar.label)
            .accessibilityValue(bar.display)
        }
        .chartYAxis {
            AxisMarks(position: .leading) { _ in
                AxisGridLine().foregroundStyle(theme.ruleSoft)
                AxisValueLabel().foregroundStyle(theme.text3)
            }
        }
        .chartXAxis {
            AxisMarks { _ in
                AxisValueLabel().foregroundStyle(theme.text2)
            }
        }
        .frame(height: 160)
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityLabel(title)
    }
}

struct AnalyticsNote: View {
    let text: String

    @Environment(\.mxTheme) private var theme

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text)
            .mxFont(.meta)
            .foregroundStyle(theme.text2)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, MXSpace.pageX)
            .padding(.bottom, MXSpace.s)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct AnalyticsFacts: View {
    let facts: [(String, String)]

    @Environment(\.mxTheme) private var theme

    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(facts.enumerated()), id: \.offset) { _, fact in
                HStack(alignment: .firstTextBaseline, spacing: MXSpace.m) {
                    Text(fact.0)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                    Spacer(minLength: MXSpace.s)
                    Text(fact.1)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(theme.text1)
                        .multilineTextAlignment(.trailing)
                        .monospacedDigit()
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.s)
                .accessibilityElement(children: .combine)
            }
        }
    }
}

struct AnalyticsRow: View {
    let title: String
    let meta: String?
    let aside: String?
    var asideTone: MXTone = .secondary
    var identifier: String?
    var action: (() -> Void)?

    @Environment(\.mxTheme) private var theme

    var body: some View {
        let row = MXRow(
            primary: title,
            secondary: meta,
            leadWidth: nil,
            accessibilityLabel: ModeText.joined([title, meta, aside])
        ) {
            EmptyView()
        } trail: {
            if let aside {
                MXRowTime(aside, tone: asideTone)
            }
        }
        if let action {
            Button(action: action) { row }
                .buttonStyle(.mxRow)
                .accessibilityIdentifier(identifier ?? "")
        } else {
            row
        }
    }
}

struct AnalyticsLoader<Key: Hashable, Value, Content: View>: View {
    private struct Token: Hashable {
        let key: Key
        let attempt: Int
    }

    let place: String
    let key: Key
    let rows: Int
    let load: @MainActor (AppStore) async throws -> Value
    let sample: @MainActor () -> Value
    let content: (Value) -> Content

    @Environment(AppStore.self) private var store
    @State private var state: ModeLoad<Value> = .loading
    @State private var attempt = 0

    init(
        place: String,
        key: Key,
        rows: Int = 5,
        load: @escaping @MainActor (AppStore) async throws -> Value,
        sample: @escaping @MainActor () -> Value,
        @ViewBuilder content: @escaping (Value) -> Content
    ) {
        self.place = place
        self.key = key
        self.rows = rows
        self.load = load
        self.sample = sample
        self.content = content
    }

    var body: some View {
        Group {
            switch state {
            case .loading:
                MXSkeletonList(isLoading: true, rowCount: rows, hasLead: false) { EmptyView() }
            case .failed(let error):
                ModeLoadFailureView(place: place, error: error) { attempt += 1 }
            case .loaded(let value):
                content(value)
            }
        }
        .task(id: Token(key: key, attempt: attempt)) { await run() }
    }

    private func run() async {
        if store.isSampleMode {
            state = .loaded(sample())
            return
        }
        if state.value == nil { state = .loading }
        do {
            state = .loaded(try await load(store))
        } catch is CancellationError {
            return
        } catch {
            state = .failed(ModeLoadError(error, isOffline: store.isOffline))
        }
    }
}

enum AnalyticsText {
    static let openEnded: Int64 = 4_294_967_295

    static func bucketLabel(upper: Int64, previous: Int64?) -> String {
        if upper >= openEnded { return "\(ModeCount.duration(Double(previous ?? 0))) or more" }
        return "under \(ModeCount.duration(Double(upper)))"
    }

    static func percent(_ fraction: Double) -> String {
        "\(Int((fraction * 100).rounded()))%"
    }

    static func shortDate(_ date: Date) -> String {
        date.formatted(.dateTime.day().month(.abbreviated).year())
    }

    static func subject(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? "(no subject)" : trimmed
    }

    static func name(_ displayName: String?, email: String) -> String {
        guard let name = displayName?.trimmingCharacters(in: .whitespaces), !name.isEmpty else { return email }
        return name
    }

    static func drillFrom(_ email: String) -> String {
        "from:\(ModeFeedback.searchValue(email))"
    }
}
