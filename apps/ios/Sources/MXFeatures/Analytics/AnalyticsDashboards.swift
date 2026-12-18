import SwiftUI

struct StorageDashboardView: View {
    enum GroupBy: String, Hashable {
        case sender
        case mimetype
        case label

        var title: String {
            switch self {
            case .sender: "Sender"
            case .mimetype: "File type"
            case .label: "Label"
            }
        }

        var searchField: String? {
            switch self {
            case .sender: "from"
            case .label: "label"
            case .mimetype: nil
            }
        }
    }

    private struct BreakdownKey: Hashable {
        let groupBy: GroupBy
        let refresh: Int
    }

    private struct LargestKey: Hashable {
        let range: AnalyticsRange
        let refresh: Int
    }

    let range: AnalyticsRange
    let refresh: Int

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var groupBy: GroupBy = .sender
    @State private var filter = ""

    var body: some View {
        MXSectionHeader("Storage by \(groupBy.title.lowercased())")
        MXSegmentedControl(selection: $groupBy, segments: [
            MXSegment(.sender, title: GroupBy.sender.title),
            MXSegment(.mimetype, title: GroupBy.mimetype.title),
            MXSegment(.label, title: GroupBy.label.title)
        ])
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityIdentifier("analytics.storage.group")
        AnalyticsNote(groupBy.searchField == nil
            ? "Local message and attachment size across all dates."
            : "Local message and attachment size across all dates. Tap a row to search by \(groupBy.title.lowercased()).")
        TextField("Filter rows", text: $filter)
            .mxFont(.body)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .padding(.horizontal, MXSpace.m)
            .frame(minHeight: MXHit.min)
            .background(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous).fill(theme.inkLamp))
            .padding(.horizontal, MXSpace.pageX)
            .padding(.bottom, MXSpace.s)
            .accessibilityIdentifier("analytics.storage.filter")
        AnalyticsLoader(
            place: "Storage",
            key: BreakdownKey(groupBy: groupBy, refresh: refresh),
            load: { [groupBy] store in try await store.api.fetchStorageBreakdown(groupBy: groupBy.rawValue) },
            sample: { [groupBy] in SampleMailboxProvider.storageBreakdown(groupBy: groupBy.rawValue) }
        ) { buckets in
            breakdown(buckets)
        }

        MXSectionHeader("Largest messages")
        AnalyticsNote("Tap one to search mail from its sender.")
        AnalyticsLoader(
            place: "Largest messages",
            key: LargestKey(range: range, refresh: refresh),
            load: { [range] store in try await store.api.fetchLargestMessages(sinceDays: range.days) },
            sample: { SampleMailboxProvider.largestMessages() }
        ) { rows in
            if rows.isEmpty {
                MXEmptyState(title: "Nothing in this window.", next: "Widen the range to look further back.")
            } else {
                ForEach(rows) { row in
                    AnalyticsRow(
                        title: AnalyticsText.subject(row.subject),
                        meta: "\(row.from_email) · \(MXDate.compact(row.date))",
                        aside: ModeCount.bytes(row.size_bytes),
                        identifier: "analytics.largest.\(row.message_id)"
                    ) {
                        ModeFeedback.openSearch(store, query: AnalyticsText.drillFrom(row.from_email))
                    }
                }
            }
        }
    }

    private func searchAction(_ key: String) -> (() -> Void)? {
        guard let field = groupBy.searchField else { return nil }
        let store = store
        return { ModeFeedback.openSearch(store, query: "\(field):\(ModeFeedback.searchValue(key))") }
    }

    @ViewBuilder
    private func breakdown(_ buckets: [MxrStorageBucket]) -> some View {
        let needle = filter.trimmingCharacters(in: .whitespaces).lowercased()
        let rows = needle.isEmpty ? buckets : buckets.filter { $0.key.lowercased().contains(needle) }
        if rows.isEmpty {
            MXEmptyState(
                title: needle.isEmpty ? "No storage data yet." : "No rows match the filter.",
                next: needle.isEmpty ? "Sync mail, then rebuild analytics." : "Clear the filter to see every row."
            )
        } else {
            AnalyticsBarChart(
                title: "Storage by \(groupBy.title.lowercased())",
                bars: rows.map { AnalyticsBar(id: $0.key, label: $0.key, value: Double($0.bytes), display: ModeCount.bytes($0.bytes)) }
            )
            ForEach(rows) { row in
                AnalyticsRow(
                    title: row.key,
                    meta: ModeCount.plural(row.count, "message"),
                    aside: ModeCount.bytes(row.bytes),
                    identifier: "analytics.storage.\(row.key)",
                    action: searchAction(row.key)
                )
            }
        }
    }
}

struct StaleDashboardView: View {
    enum Perspective: String, Hashable {
        case mine
        case theirs
    }

    private struct Key: Hashable {
        let perspective: Perspective
        let range: AnalyticsRange
        let refresh: Int
    }

    let range: AnalyticsRange
    let refresh: Int
    let onNavigate: (AppRoute) -> Void

    @State private var perspective: Perspective = .mine

    var body: some View {
        MXSegmentedControl(selection: $perspective, segments: [
            MXSegment(.mine, title: "I owe"),
            MXSegment(.theirs, title: "They owe")
        ])
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityIdentifier("analytics.stale.side")
        AnalyticsNote(perspective == .mine
            ? "Conversations silent for more than 14 days where the last message came to you."
            : "Conversations silent for more than 14 days where you sent the last message.")
        AnalyticsLoader(
            place: "Stale threads",
            key: Key(perspective: perspective, range: range, refresh: refresh),
            load: { [perspective, range] store in
                try await store.api.fetchStaleThreads(perspective: perspective.rawValue, withinDays: range.days)
            },
            sample: { [perspective] in SampleMailboxProvider.staleThreads(perspective: perspective.rawValue) }
        ) { rows in
            if rows.isEmpty {
                MXEmptyState(title: "Nothing stale in this window.", next: "Every conversation in range has moved in the last two weeks.")
            } else {
                MXSectionHeader("Stale threads", count: rows.count)
                AnalyticsBarChart(
                    title: "Days without a reply",
                    bars: rows.map {
                        AnalyticsBar(id: $0.thread_id, label: $0.counterparty_email, value: Double($0.days_stale), display: ModeCount.plural($0.days_stale, "day"))
                    }
                )
                ForEach(rows) { row in
                    AnalyticsRow(
                        title: AnalyticsText.subject(row.latest_subject),
                        meta: "\(row.counterparty_email) · last \(MXDate.compact(row.latest_date))",
                        aside: ModeCount.plural(row.days_stale, "day"),
                        identifier: "analytics.stale.\(row.thread_id)"
                    ) {
                        onNavigate(.thread(threadID: row.thread_id))
                    }
                }
            }
        }
    }
}

struct ContactsDashboardView: View {
    private struct AsymmetryKey: Hashable {
        let refresh: Int
    }

    private struct DecayKey: Hashable {
        let threshold: Int
        let refresh: Int
    }

    let refresh: Int

    @Environment(AppStore.self) private var store
    @State private var threshold = 30

    var body: some View {
        MXSectionHeader("Asymmetry")
        AnalyticsNote("Contacts who write far more than you reply, or the reverse. Tap one to search their mail.")
        AnalyticsLoader(
            place: "Asymmetry",
            key: AsymmetryKey(refresh: refresh),
            load: { store in try await store.api.fetchContactAsymmetry() },
            sample: { SampleMailboxProvider.contactAsymmetry() }
        ) { rows in
            if rows.isEmpty {
                MXEmptyState(title: "No contact data yet.", next: "Contacts appear after mail syncs.")
            } else {
                AnalyticsBarChart(
                    title: "Contact asymmetry",
                    bars: rows.map {
                        AnalyticsBar(
                            id: $0.email,
                            label: AnalyticsText.name($0.display_name, email: $0.email),
                            value: abs($0.asymmetry),
                            display: AnalyticsText.percent($0.asymmetry)
                        )
                    }
                )
                ForEach(rows) { row in
                    AnalyticsRow(
                        title: AnalyticsText.name(row.display_name, email: row.email),
                        meta: "\(row.email) · \(row.total_inbound) in, \(row.total_outbound) out",
                        aside: AnalyticsText.percent(row.asymmetry),
                        identifier: "analytics.asymmetry.\(row.email)"
                    ) {
                        ModeFeedback.openSearch(store, query: AnalyticsText.drillFrom(row.email))
                    }
                }
            }
        }

        MXSectionHeader("Gone quiet")
        MXSegmentedControl(selection: $threshold, segments: [
            MXSegment(14, title: "14 days"),
            MXSegment(30, title: "30 days"),
            MXSegment(60, title: "60 days"),
            MXSegment(90, title: "90 days")
        ])
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityIdentifier("analytics.decay.threshold")
        AnalyticsNote("No mail from them for at least \(ModeCount.plural(threshold, "day")).")
        AnalyticsLoader(
            place: "Quiet contacts",
            key: DecayKey(threshold: threshold, refresh: refresh),
            load: { [threshold] store in try await store.api.fetchContactDecay(thresholdDays: threshold) },
            sample: { [threshold] in SampleMailboxProvider.contactDecay().filter { $0.days_since_inbound >= Int64(threshold) } }
        ) { rows in
            if rows.isEmpty {
                MXEmptyState(title: "Nobody has gone quiet.", next: "Pick a shorter time to see contacts fading sooner.")
            } else {
                ForEach(rows) { row in
                    AnalyticsRow(
                        title: AnalyticsText.name(row.display_name, email: row.email),
                        meta: "\(row.email) · last heard \(MXDate.compact(row.last_inbound_at))",
                        aside: ModeCount.plural(row.days_since_inbound, "day"),
                        identifier: "analytics.decay.\(row.email)"
                    ) {
                        ModeFeedback.openSearch(store, query: AnalyticsText.drillFrom(row.email))
                    }
                }
            }
        }
    }
}

struct ResponseTimeDashboardView: View {
    enum Direction: String, Hashable {
        case theyReplied = "they_replied"
        case iReplied = "i_replied"
    }

    private struct Key: Hashable {
        let direction: Direction
        let range: AnalyticsRange
        let refresh: Int
    }

    let range: AnalyticsRange
    let refresh: Int

    @State private var direction: Direction = .theyReplied

    var body: some View {
        MXSegmentedControl(selection: $direction, segments: [
            MXSegment(.theyReplied, title: "Their replies"),
            MXSegment(.iReplied, title: "My replies")
        ])
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityIdentifier("analytics.response.direction")
        AnalyticsNote(
            (direction == .theyReplied
                ? "How long others take to answer mail you sent."
                : "How long you take to answer mail you received.")
                + " Business-hours figures ignore nights and weekends."
        )
        AnalyticsLoader(
            place: "Response time",
            key: Key(direction: direction, range: range, refresh: refresh),
            rows: 4,
            load: { [direction, range] store in
                try await store.api.fetchResponseTime(sinceDays: range.days, direction: direction.rawValue)
            },
            sample: { [direction] in SampleMailboxProvider.responseTime(direction: direction.rawValue) }
        ) { summary in
            if summary.sample_count == 0 {
                MXEmptyState(title: "No reply pairs in this window.", next: "Widen the range, or switch direction.")
            } else {
                AnalyticsFacts(facts: [
                    ("Median", ModeCount.duration(summary.clock_p50_seconds)),
                    ("90th percentile", ModeCount.duration(summary.clock_p90_seconds)),
                    ("Median, business hours", businessHours(summary.business_hours_p50_seconds)),
                    ("90th, business hours", businessHours(summary.business_hours_p90_seconds)),
                    ("Samples", ModeCount.plural(summary.sample_count, "reply", "replies"))
                ])
                if !summary.histogram.isEmpty {
                    MXSectionHeader("Distribution")
                    AnalyticsBarChart(title: "Reply time distribution", bars: bars(summary.histogram), limit: summary.histogram.count)
                }
            }
        }
    }

    private func businessHours(_ seconds: Double?) -> String {
        guard let seconds, seconds > 0 else { return "not worked out yet" }
        return ModeCount.duration(seconds)
    }

    private func bars(_ histogram: [MxrResponseTimeBucket]) -> [AnalyticsBar] {
        histogram.enumerated().map { index, bucket in
            AnalyticsBar(
                id: String(bucket.upper_bound_seconds),
                label: AnalyticsText.bucketLabel(
                    upper: bucket.upper_bound_seconds,
                    previous: index > 0 ? histogram[index - 1].upper_bound_seconds : nil
                ),
                value: Double(bucket.count),
                display: ModeCount.plural(bucket.count, "reply", "replies")
            )
        }
    }
}
