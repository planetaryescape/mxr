import SwiftUI

extension AppStore {
    var newSenders: [MxrScreenerQueueEntry] {
        var seen = Set<String>()
        return screenerQueue.filter { item in
            if let scope = selectedAccountID, !item.account_id.isEmpty, item.account_id != scope {
                return false
            }
            let email = item.sender_email.lowercased()
            return !(isSampleMode && sampleScreenedSenders.contains(email))
                && seen.insert("\(item.account_id):\(email)").inserted
        }
    }

    var needsSortingItems: [MxrNotSureItem] {
        var seen = Set<String>()
        return (arrivalsData?.not_sure ?? []).filter { item in
            let email = item.sender_email.lowercased()
            return !(isSampleMode && sampleScreenedSenders.contains(email))
                && seen.insert(item.message_id).inserted
        }
    }

    var needsSortingCount: Int {
        max(needsSortingItems.count, Int(arrivalsData?.not_sure_pending_total ?? 0))
    }

    var tonightReading: [MxrReadingItem] {
        (readingData?.bands.flatMap(\.items) ?? []).filter { !$0.on_later }
    }

    var updatesUnseenCount: Int {
        guard let data = updatesData else { return 0 }
        let lines = data.needs_a_look + data.changed + data.routine
        return lines.filter { $0.unread ?? false }.count
    }

    var updatesPendingSinceCount: Int {
        Int(updatesData?.since.message_count ?? 0)
    }
}

struct HomeCard<Content: View>: View {
    @Environment(\.mxTheme) private var theme
    private let content: Content

    init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            content
        }
        .background(
            RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                .fill(theme.inkLamp)
        )
        .clipShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
        .padding(.horizontal, MXSpace.pageX)
    }
}

struct HomeGlyphTile: View {
    @Environment(\.mxTheme) private var theme
    let glyph: MXGlyph
    var size: CGFloat = MXSize.modeTile

    private var color: Color {
        if theme.neutralMarks { return theme.text1 }
        switch glyph {
        case .todo: return theme.accountColors(for: .green).fill
        case .updates: return theme.cue
        case .reading: return theme.accountColors(for: .purple).fill
        case .archive: return theme.text2
        case .arrivals: return theme.pending
        default: return theme.signal
        }
    }

    var body: some View {
        MXIcon(glyph, size: .row)
            .symbolVariant(.fill)
            .foregroundStyle(color)
            .frame(width: size, height: size)
            .background(
                RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
                    .fill(color.opacity(theme.isDark ? 0.14 : 0.09))
            )
            .accessibilityHidden(true)
    }
}

struct HomeCount: View {
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    let count: Int

    var body: some View {
        if count > 0 {
            Text(count, format: .number)
                .mxFont(.meta, weight: 600)
                .monospacedDigit()
                .foregroundStyle(theme.neutralMarks ? theme.text1 : theme.text2)
                .padding(.horizontal, MXSpace.s)
                .frame(minWidth: MXSize.countHeight, minHeight: MXSize.countHeight)
                .background(theme.neutralMarks ? theme.inkDesk : theme.text2.opacity(0.1), in: Capsule())
                .fixedSize()
                .contentTransition(.numericText(value: Double(count)))
                .animation(reduceMotion ? nil : MXMotion.easeOut(duration: MXMotion.base), value: count)
        }
    }
}

struct HomeBundleRow: View {
    @Environment(\.mxTheme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize

    let glyph: MXGlyph
    let title: String
    let summary: String?
    let count: Int
    let showsDivider: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: MXSpace.m) {
                HomeGlyphTile(glyph: glyph)
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    Text(title)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(theme.text1)
                    if let summary, !summary.isEmpty {
                        Text(summary)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
                    }
                    if typeSize.isAccessibilitySize {
                        HomeCount(count: count)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if !typeSize.isAccessibilitySize {
                    HomeCount(count: count)
                }
                MXIcon(.chevronRight, size: .meta)
                    .foregroundStyle(theme.text3)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, MXSpace.l)
            .padding(.vertical, MXSpace.m)
            .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .overlay(alignment: .bottom) {
            if showsDivider {
                MXHairline()
                    .padding(.leading, MXSpace.l + MXSize.modeTile + MXSpace.m)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(ModeText.joined([title, count > 0 ? "\(count)" : nil, summary]) ?? title)
    }
}

struct HomeSectionTitle: View {
    @Environment(\.mxTheme) private var theme
    let title: String
    let count: Int
    let actionTitle: String?
    let action: (() -> Void)?

    init(_ title: String, count: Int = 0, actionTitle: String? = nil, action: (() -> Void)? = nil) {
        self.title = title
        self.count = count
        self.actionTitle = actionTitle
        self.action = action
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            HStack(spacing: MXSpace.s) {
                Text(title)
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)
                HomeCount(count: count)
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            Spacer(minLength: MXSpace.s)
            if let actionTitle, let action {
                Button(actionTitle, action: action)
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.xl)
        .padding(.bottom, MXSpace.s)
    }
}
