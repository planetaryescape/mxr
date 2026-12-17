import SwiftUI

extension AppStore {
    var newSenders: [MxrNotSureItem] {
        var seen = Set<String>()
        return (arrivalsData?.not_sure ?? []).filter { item in
            let email = item.sender_email.lowercased()
            return !(isSampleMode && sampleScreenedSenders.contains(email)) && seen.insert(email).inserted
        }
    }

    var tonightReading: [MxrReadingItem] {
        (readingData?.bands.flatMap(\.items) ?? []).filter { !$0.on_later }
    }

    var updatesUnseenCount: Int {
        guard let data = updatesData else { return 0 }
        let lines = data.needs_a_look + data.changed + data.routine
        return lines.filter { $0.unread ?? false }.count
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
    var size: CGFloat = 32

    var body: some View {
        MXIcon(glyph, size: .row)
            .foregroundStyle(theme.signal)
            .frame(width: size, height: size)
            .background(
                RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
                    .fill(theme.signalSoft)
            )
            .accessibilityHidden(true)
    }
}

struct HomeBundleRow: View {
    @Environment(\.mxTheme) private var theme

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
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(theme.text1)
                    if let summary, !summary.isEmpty {
                        Text(summary)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: MXSpace.s)
                if count > 0 {
                    Text("\(count)")
                        .mxFont(.meta)
                        .monospacedDigit()
                        .foregroundStyle(theme.text2)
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
                    .padding(.leading, MXSpace.l + 32 + MXSpace.m)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(ModeText.joined([title, count > 0 ? "\(count)" : nil, summary]) ?? title)
    }
}

struct HomeSectionTitle: View {
    @Environment(\.mxTheme) private var theme
    let title: String
    let actionTitle: String?
    let action: (() -> Void)?

    init(_ title: String, actionTitle: String? = nil, action: (() -> Void)? = nil) {
        self.title = title
        self.actionTitle = actionTitle
        self.action = action
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(title)
                .mxFont(.title)
                .foregroundStyle(theme.text1)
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
