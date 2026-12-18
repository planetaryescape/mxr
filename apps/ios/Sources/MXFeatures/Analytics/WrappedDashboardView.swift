import SwiftUI
import UIKit

enum WrappedText {
    static let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]

    struct Tile: Hashable {
        let title: String
        let value: String
        let meta: String
    }

    static func window(_ summary: MxrWrappedSummary) -> String {
        "\(AnalyticsText.shortDate(summary.window_start)) to \(AnalyticsText.shortDate(summary.window_end))"
    }

    static func tiles(_ summary: MxrWrappedSummary) -> [Tile] {
        let volume = summary.volume
        var tiles = [
            Tile(
                title: "Messages",
                value: summary.totalMessages.formatted(),
                meta: "\(volume.inbound_count.formatted()) received, \(volume.outbound_count.formatted()) sent"
            )
        ]
        if let day = summary.time_patterns.busiest_day_of_week {
            tiles.append(Tile(title: "Busiest day", value: day, meta: ModeCount.plural(summary.time_patterns.busiest_day_of_week_count, "message")))
        }
        if let top = summary.top_contacts.most_emailed_to_me.first {
            tiles.append(Tile(title: "Wrote to you most", value: AnalyticsText.name(top.display_name, email: top.email), meta: ModeCount.plural(top.count, "message")))
        }
        if let reply = summary.reply_discipline {
            tiles.append(Tile(title: "Median reply", value: ModeCount.duration(reply.clock_p50_seconds), meta: ModeCount.plural(reply.sample_count, "reply", "replies")))
        }
        tiles.append(Tile(
            title: "Stored",
            value: ModeCount.bytes(summary.storage.total_bytes),
            meta: summary.storage.top_mimetype.map { "mostly \($0.key)" } ?? ""
        ))
        if let longest = summary.superlatives.longest_thread {
            tiles.append(Tile(title: "Longest thread", value: ModeCount.plural(longest.message_count, "message"), meta: longest.subject))
        }
        return tiles
    }

    static func summaryText(_ summary: MxrWrappedSummary) -> String {
        var lines = ["mxr wrapped: \(window(summary))"]
        for tile in tiles(summary) {
            lines.append(tile.meta.isEmpty ? "\(tile.title): \(tile.value)" : "\(tile.title): \(tile.value) (\(tile.meta))")
        }
        return lines.joined(separator: "\n")
    }

    static func step(_ index: Int, by step: Int, count: Int) -> Int {
        guard count > 0 else { return 0 }
        return min(max(index + step, 0), count - 1)
    }

    static func busiestHour(_ hour: Int?) -> String {
        guard let hour else { return "n/a" }
        return String(format: "%02d:00", hour)
    }
}

struct WrappedDashboardView: View {
    private struct Key: Hashable {
        let range: AnalyticsRange
        let refresh: Int
    }

    let range: AnalyticsRange
    let refresh: Int
    let onNavigate: (AppRoute) -> Void

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var isStory = false

    var body: some View {
        AnalyticsLoader(
            place: "Wrapped",
            key: Key(range: range, refresh: refresh),
            rows: 8,
            load: { [range] store in
                let now = Date.now
                return Optional(try await store.api.fetchWrapped(since: now.addingTimeInterval(-Double(range.days) * 86_400), until: now))
            },
            sample: { [range] in
                let now = Date.now
                return SampleMailboxProvider.wrapped(since: now.addingTimeInterval(-Double(range.days) * 86_400), until: now)
            }
        ) { summary in
            if let summary, summary.totalMessages > 0 {
                controls(summary)
                if isStory {
                    WrappedStoryView(tiles: WrappedText.tiles(summary))
                } else {
                    sections(summary)
                }
            } else {
                MXEmptyState(title: "No mail in this window.", next: "Pick a longer range to build a Wrapped.")
            }
        }
    }

    private func controls(_ summary: MxrWrappedSummary) -> some View {
        HStack(spacing: MXSpace.s) {
            Button("Copy summary") {
                UIPasteboard.general.string = WrappedText.summaryText(summary)
                ModeFeedback.done(store, "Wrapped summary copied", glyph: .copy)
            }
            .buttonStyle(MXQuietButtonStyle(tone: .signal))
            .accessibilityIdentifier("analytics.wrapped.copy")
            Spacer(minLength: MXSpace.s)
            Button(isStory ? "Show everything" : "Story mode") { isStory.toggle() }
                .buttonStyle(MXQuietButtonStyle(tone: .secondary))
                .accessibilityAddTraits(isStory ? .isSelected : [])
                .accessibilityIdentifier("analytics.wrapped.story")
        }
        .padding(.horizontal, MXSpace.pageX)
    }

    @ViewBuilder
    private func sections(_ summary: MxrWrappedSummary) -> some View {
        let volume = summary.volume
        let when = summary.time_patterns
        MXSectionHeader("Volume", detail: WrappedText.window(summary))
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            Text(summary.totalMessages.formatted())
                .mxFont(.largeTitle)
                .monospacedDigit()
                .foregroundStyle(theme.text1)
            Text("\(volume.inbound_count.formatted()) received, \(volume.outbound_count.formatted()) sent, across \(ModeCount.plural(volume.thread_count, "thread"))")
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityElement(children: .combine)

        MXSectionHeader("When")
        AnalyticsFacts(facts: [
            ("Busiest day", when.busiest_day_of_week ?? "n/a"),
            ("Busiest hour (UTC)", WrappedText.busiestHour(when.busiest_hour_utc)),
            ("Busiest date", when.busiest_date.map { "\(AnalyticsText.shortDate($0)) (\(ModeCount.plural(when.busiest_date_count, "message")))" } ?? "n/a")
        ])
        if !when.day_of_week_distribution.isEmpty {
            AnalyticsColumnChart(
                title: "Messages by day of week",
                bars: when.day_of_week_distribution.enumerated().map { index, count in
                    let day = index < WrappedText.days.count ? WrappedText.days[index] : String(index)
                    return AnalyticsBar(id: day, label: day, value: Double(count), display: count.formatted())
                }
            )
        }

        MXSectionHeader("People who wrote most")
        if summary.top_contacts.most_emailed_to_me.isEmpty {
            AnalyticsNote("Nobody yet.")
        } else {
            ForEach(summary.top_contacts.most_emailed_to_me) { contact in
                AnalyticsRow(
                    title: AnalyticsText.name(contact.display_name, email: contact.email),
                    meta: contact.email,
                    aside: ModeCount.plural(contact.count, "message"),
                    identifier: "analytics.wrapped.contact.\(contact.email)"
                ) {
                    ModeFeedback.openSearch(store, query: AnalyticsText.drillFrom(contact.email))
                }
            }
        }

        MXSectionHeader("Replies")
        if let reply = summary.reply_discipline {
            AnalyticsFacts(facts: [
                ("Median reply", ModeCount.duration(reply.clock_p50_seconds)),
                ("90th percentile", ModeCount.duration(reply.clock_p90_seconds)),
                ("Fastest", reply.fastest.map { "\(ModeCount.duration($0.latency_seconds)) to \($0.counterparty_email)" } ?? "n/a"),
                ("Slowest", reply.slowest.map { "\(ModeCount.duration($0.latency_seconds)) to \($0.counterparty_email)" } ?? "n/a")
            ])
        } else {
            AnalyticsNote("No replies sent in this window.")
        }

        MXSectionHeader("Storage and newsletters")
        AnalyticsFacts(facts: [
            ("Stored", ModeCount.bytes(summary.storage.total_bytes)),
            ("Heaviest type", summary.storage.top_mimetype.map { "\($0.key) (\(ModeCount.bytes($0.bytes)))" } ?? "n/a"),
            ("Mailing lists", summary.newsletters.unique_lists.formatted()),
            ("Share of inbound", "\(Int(summary.newsletters.list_share_of_inbound_pct.rounded()))%")
        ])
        if let heaviest = summary.storage.heaviest_message {
            AnalyticsRow(
                title: AnalyticsText.subject(heaviest.subject),
                meta: "Heaviest message · \(heaviest.from_email)",
                aside: ModeCount.bytes(heaviest.size_bytes),
                identifier: "analytics.wrapped.heaviest"
            ) {
                ModeFeedback.openSearch(store, query: AnalyticsText.drillFrom(heaviest.from_email))
            }
        }

        if summary.superlatives.longest_thread != nil || summary.superlatives.most_ghosted != nil {
            MXSectionHeader("Superlatives")
            if let longest = summary.superlatives.longest_thread {
                AnalyticsRow(
                    title: AnalyticsText.subject(longest.subject),
                    meta: "Longest thread · \(ModeCount.plural(longest.message_count, "message"))",
                    aside: nil,
                    identifier: "analytics.wrapped.longest"
                ) {
                    onNavigate(.thread(threadID: longest.thread_id))
                }
            }
            if let ghosted = summary.superlatives.most_ghosted {
                AnalyticsRow(
                    title: ghosted.email,
                    meta: "Most ghosted · \(ghosted.inbound_count) in, \(ghosted.outbound_count) out",
                    aside: nil,
                    identifier: "analytics.wrapped.ghosted"
                ) {
                    ModeFeedback.openSearch(store, query: AnalyticsText.drillFrom(ghosted.email))
                }
            }
        }
    }
}

struct WrappedStoryView: View {
    let tiles: [WrappedText.Tile]

    @Environment(\.mxTheme) private var theme
    @State private var index = 0

    var body: some View {
        let current = tiles[min(index, max(tiles.count - 1, 0))]
        VStack(alignment: .leading, spacing: MXSpace.m) {
            Text("\(index + 1) of \(tiles.count)")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
            Text(current.title)
                .mxFont(.heading)
                .foregroundStyle(theme.text2)
            Text(current.value)
                .mxFont(.largeTitle)
                .foregroundStyle(theme.text1)
                .lineLimit(3)
                .minimumScaleFactor(0.6)
            if !current.meta.isEmpty {
                Text(current.meta)
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
            }
            HStack(spacing: MXSpace.s) {
                Button {
                    move(-1)
                } label: {
                    MXIcon(.chevronRight, size: .row)
                        .rotationEffect(.degrees(180))
                        .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                }
                .buttonStyle(MXQuietButtonStyle(tone: .secondary))
                .disabled(index == 0)
                .accessibilityLabel("Previous")
                Button {
                    move(1)
                } label: {
                    MXIcon(.chevronRight, size: .row)
                        .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                }
                .buttonStyle(MXQuietButtonStyle(tone: .secondary))
                .disabled(index >= tiles.count - 1)
                .accessibilityLabel("Next")
            }
        }
        .padding(MXSpace.l)
        .frame(maxWidth: .infinity, minHeight: 280, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous).fill(theme.inkLamp))
        .contentShape(Rectangle())
        .simultaneousGesture(
            DragGesture(minimumDistance: 24).onEnded { value in
                let dx = value.translation.width
                guard abs(dx) > abs(value.translation.height) * 1.5 else { return }
                move(dx < 0 ? 1 : -1)
            }
        )
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.m)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Wrapped story")
        .accessibilityIdentifier("analytics.wrapped.storyCard")
    }

    private func move(_ step: Int) {
        index = WrappedText.step(index, by: step, count: tiles.count)
    }
}
