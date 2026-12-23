import CoreText
import SwiftUI
import UIKit

public struct MXFontAxes: Sendable, Hashable {
    public var weight: Double
    public var casual: Double
    public var mono: Double
    public var slant: Double
    public var cursive: Double

    public init(weight: Double, casual: Double = 0, mono: Double = 0, slant: Double = 0, cursive: Double = 0) {
        self.weight = weight
        self.casual = casual
        self.mono = mono
        self.slant = slant
        self.cursive = cursive
    }
}

public enum MXFontRole: String, CaseIterable, Sendable {
    case largeTitle
    case display
    case title
    case heading
    case body
    case bodyStrong
    case control
    case reading
    case meta
    case eyebrow

    public var size: CGFloat {
        switch self {
        case .largeTitle: 34
        case .display: 28
        case .title: 20
        case .heading: 17
        case .body, .bodyStrong: 17
        case .control: 15
        case .reading: 17
        case .meta: 13
        case .eyebrow: 13
        }
    }

    public var lineHeight: CGFloat {
        switch self {
        case .largeTitle: 41
        case .display: 34
        case .title: 25
        case .heading: 22
        case .body, .bodyStrong: 22
        case .control: 20
        case .reading: 26
        case .meta: 18
        case .eyebrow: 18
        }
    }

    public var textStyle: UIFont.TextStyle {
        switch self {
        case .largeTitle: .largeTitle
        case .display: .title1
        case .title: .title3
        case .heading: .headline
        case .body, .bodyStrong: .callout
        case .control: .subheadline
        case .reading: .body
        case .meta: .footnote
        case .eyebrow: .caption1
        }
    }

    public var swiftUITextStyle: Font.TextStyle {
        switch self {
        case .largeTitle: .largeTitle
        case .display: .title
        case .title: .title3
        case .heading: .headline
        case .body, .bodyStrong: .callout
        case .control: .subheadline
        case .reading: .body
        case .meta: .footnote
        case .eyebrow: .caption
        }
    }

    public var maximumSize: CGFloat {
        switch self {
        case .largeTitle: 56
        case .display: 48
        case .title: 36
        case .heading: 32
        case .body, .bodyStrong: 30
        case .control: 28
        case .reading: 34
        case .meta: 24
        case .eyebrow: 20
        }
    }

    public var axes: MXFontAxes {
        switch self {
        case .largeTitle: MXFontAxes(weight: 700)
        case .display: MXFontAxes(weight: 650)
        case .title: MXFontAxes(weight: 600)
        case .heading: MXFontAxes(weight: 600)
        case .body: MXFontAxes(weight: 420)
        case .bodyStrong: MXFontAxes(weight: 600)
        case .control: MXFontAxes(weight: 520)
        case .reading: MXFontAxes(weight: 400)
        case .meta: MXFontAxes(weight: 400)
        case .eyebrow: MXFontAxes(weight: 600)
        }
    }

    public var usesTabularFigures: Bool { self == .meta || self == .eyebrow }

    public var isUppercase: Bool { self == .eyebrow }

    public var trackingEm: CGFloat { self == .eyebrow ? 0.02 : 0 }
}

public struct MXResolvedFont {
    public let uiFont: UIFont
    public let font: Font
    public let pointSize: CGFloat
    public let lineHeight: CGFloat
    public let lineSpacing: CGFloat
    public let tracking: CGFloat
}

@MainActor
public enum MXFontFactory {
    public static let maximumBoldWeight: Double = 800
    public static let readerOffsetRange: ClosedRange<Int> = -2...4

    private struct CacheKey: Hashable {
        let axes: MXFontAxes
        let pointSize: CGFloat
        let tabular: Bool
        let stylisticSets: Bool
    }

    private static var cache: [CacheKey: UIFont] = [:]
    public static func scaledSize(
        _ base: CGFloat,
        textStyle: UIFont.TextStyle,
        maximum: CGFloat,
        dynamicTypeSize: DynamicTypeSize
    ) -> CGFloat {
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(dynamicTypeSize))
        let scaled = UIFontMetrics(forTextStyle: textStyle).scaledValue(for: base, compatibleWith: traits)
        return min(scaled, maximum)
    }

    public static func resolve(
        _ role: MXFontRole,
        dynamicTypeSize: DynamicTypeSize = .large,
        legibilityWeight: LegibilityWeight? = nil,
        readerOffset: Int = 0,
        weight: Double? = nil,
        mono: Bool? = nil
    ) -> MXResolvedFont {
        let scaled = scaledSize(
            role.size,
            textStyle: role.textStyle,
            maximum: role.maximumSize,
            dynamicTypeSize: dynamicTypeSize
        )
        let ratio = scaled / role.size
        var pointSize = scaled
        var lineHeight = role.lineHeight * ratio
        if role == .reading {
            let offset = CGFloat(min(max(readerOffset, readerOffsetRange.lowerBound), readerOffsetRange.upperBound))
            pointSize = max(pointSize + offset, 12)
            lineHeight = max(lineHeight + offset * role.lineHeight / role.size, pointSize)
        }
        var axes = role.axes
        if let weight { axes.weight = weight }
        if let mono { axes.mono = mono ? 1 : 0 }
        if legibilityWeight == .bold {
            axes.weight = min(axes.weight + 100, max(maximumBoldWeight, axes.weight))
        }
        let uiFont = makeFont(
            axes: axes,
            pointSize: pointSize,
            tabular: role.usesTabularFigures,
            stylisticSets: axes.mono >= 0.5
        )
        return MXResolvedFont(
            uiFont: uiFont,
            font: Font(uiFont as CTFont),
            pointSize: pointSize,
            lineHeight: lineHeight,
            lineSpacing: max(lineHeight - uiFont.lineHeight, 0),
            tracking: role.trackingEm * pointSize
        )
    }

    public static func uiFont(
        _ role: MXFontRole,
        traitCollection: UITraitCollection = .current,
        weight: Double? = nil
    ) -> UIFont {
        let dynamicTypeSize = DynamicTypeSize(traitCollection.preferredContentSizeCategory) ?? .large
        let legibility: LegibilityWeight = traitCollection.legibilityWeight == .bold ? .bold : .regular
        return resolve(role, dynamicTypeSize: dynamicTypeSize, legibilityWeight: legibility, weight: weight).uiFont
    }

    public static func makeFont(axes: MXFontAxes, pointSize: CGFloat, tabular: Bool, stylisticSets: Bool) -> UIFont {
        let key = CacheKey(axes: axes, pointSize: pointSize, tabular: tabular, stylisticSets: stylisticSets)
        if let cached = cache[key] { return cached }
        let font = fallbackFont(axes: axes, pointSize: pointSize, features: featureSettings(tabular: tabular, stylisticSets: false))
        cache[key] = font
        return font
    }

    private static func featureSettings(tabular: Bool, stylisticSets: Bool) -> [[UIFontDescriptor.FeatureKey: Int]] {
        var features: [[UIFontDescriptor.FeatureKey: Int]] = []
        if tabular {
            features.append([.type: kNumberSpacingType, .selector: kMonospacedNumbersSelector])
        }
        if stylisticSets {
            for selector in [kStylisticAltOneOnSelector, kStylisticAltTwoOnSelector, kStylisticAltThreeOnSelector] {
                features.append([.type: kStylisticAlternativesType, .selector: selector])
            }
        }
        return features
    }

    private static func fallbackFont(axes: MXFontAxes, pointSize: CGFloat, features: [[UIFontDescriptor.FeatureKey: Int]]) -> UIFont {
        let weight = systemWeight(for: axes.weight)
        let base = axes.mono >= 0.5
            ? UIFont.monospacedSystemFont(ofSize: pointSize, weight: weight)
            : UIFont.systemFont(ofSize: pointSize, weight: weight)
        let numeric = features.filter { $0[.type] == kNumberSpacingType }
        guard !numeric.isEmpty else { return base }
        let descriptor = base.fontDescriptor.addingAttributes([.featureSettings: numeric])
        return UIFont(descriptor: descriptor, size: pointSize)
    }

    private static func systemWeight(for weight: Double) -> UIFont.Weight {
        switch weight {
        case ..<250: .thin
        case ..<350: .light
        case ..<470: .regular
        case ..<560: .medium
        case ..<660: .semibold
        case ..<760: .bold
        case ..<860: .heavy
        default: .black
        }
    }
}

public struct MXFontModifier: ViewModifier {
    let role: MXFontRole
    let weight: Double?
    let mono: Bool?

    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.legibilityWeight) private var legibilityWeight
    @Environment(\.mxReaderFontOffset) private var readerOffset

    public func body(content: Content) -> some View {
        let resolved = MXFontFactory.resolve(
            role,
            dynamicTypeSize: dynamicTypeSize,
            legibilityWeight: legibilityWeight,
            readerOffset: readerOffset,
            weight: weight,
            mono: mono
        )
        content
            .font(resolved.font)
            .lineSpacing(resolved.lineSpacing)
            .tracking(resolved.tracking)
            .textCase(role.isUppercase ? .uppercase : nil)
    }
}

extension View {
    public func mxFont(_ role: MXFontRole, weight: Double? = nil, mono: Bool? = nil) -> some View {
        modifier(MXFontModifier(role: role, weight: weight, mono: mono))
    }
}

public struct MXInlineTitleModifier: ViewModifier {
    let title: String

    @Environment(\.mxTheme) private var theme

    public func body(content: Content) -> some View {
        content
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Text(title)
                        .mxFont(.title)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .accessibilityAddTraits(.isHeader)
                }
            }
    }
}

extension View {
    public func mxInlineTitle(_ title: String) -> some View {
        modifier(MXInlineTitleModifier(title: title))
    }
}

@MainActor
public enum MXNavigationBarStyle {
    public static func apply(theme: MXTheme, traitCollection: UITraitCollection = .current) {
        let largeTitle = MXFontFactory.uiFont(.largeTitle, traitCollection: traitCollection)
        let inlineTitle = MXFontFactory.uiFont(.title, traitCollection: traitCollection)
        let titleColor = UIColor(theme.text1)

        let standard = UINavigationBarAppearance()
        standard.configureWithOpaqueBackground()
        standard.backgroundEffect = nil
        standard.backgroundColor = UIColor(theme.inkRoom)
        standard.shadowColor = UIColor(theme.ruleSoft)
        standard.titleTextAttributes = [.font: inlineTitle, .foregroundColor: titleColor]
        standard.largeTitleTextAttributes = [.font: largeTitle, .foregroundColor: titleColor]

        let edge = UINavigationBarAppearance()
        edge.configureWithTransparentBackground()
        edge.shadowColor = nil
        edge.titleTextAttributes = standard.titleTextAttributes
        edge.largeTitleTextAttributes = standard.largeTitleTextAttributes

        let proxy = UINavigationBar.appearance()
        proxy.standardAppearance = standard
        proxy.compactAppearance = standard
        proxy.scrollEdgeAppearance = edge
        proxy.compactScrollEdgeAppearance = edge
        proxy.tintColor = UIColor(theme.signal)
    }
}

@MainActor
enum MXSystemChromeState {
    struct Key: Equatable {
        let theme: MXTheme
        let dynamicTypeSize: DynamicTypeSize
        let legibilityWeight: LegibilityWeight?
    }

    static var applied: Key?
}

struct MXSystemChromeModifier: ViewModifier {
    @Environment(\.mxTheme) private var theme
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.legibilityWeight) private var legibilityWeight

    func body(content: Content) -> some View {
        apply()
        return content
    }

    private func apply() {
        let key = MXSystemChromeState.Key(
            theme: theme,
            dynamicTypeSize: dynamicTypeSize,
            legibilityWeight: legibilityWeight
        )
        guard MXSystemChromeState.applied != key else { return }
        MXSystemChromeState.applied = key
        let traits = UITraitCollection { mutable in
            mutable.preferredContentSizeCategory = UIContentSizeCategory(dynamicTypeSize)
            mutable.legibilityWeight = legibilityWeight == .bold ? .bold : .regular
        }
        MXNavigationBarStyle.apply(theme: theme, traitCollection: traits)
    }
}

extension View {
    public func mxSystemChrome() -> some View {
        modifier(MXSystemChromeModifier())
    }
}
