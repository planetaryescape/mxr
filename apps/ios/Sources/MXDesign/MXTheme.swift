import SwiftUI
import UIKit

extension Color {
    init(mxHex hex: UInt32, alpha: Double = 1.0) {
        self.init(
            .sRGB,
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255,
            opacity: alpha
        )
    }
}

public enum MXThemeID: String, CaseIterable, Codable, Sendable {
    case midnight
    case light
    case eclipse
    case paper

    public var theme: MXTheme { MXTheme.theme(for: self) }

    public var isDark: Bool { self == .midnight || self == .eclipse }

    public var displayName: String {
        switch self {
        case .midnight: "Midnight"
        case .light: "Light"
        case .eclipse: "Eclipse"
        case .paper: "Paper"
        }
    }
}

public enum MXThemeMode: String, CaseIterable, Codable, Sendable {
    case system
    case midnight
    case light
    case eclipse
    case paper

    public var displayName: String {
        switch self {
        case .system: "Match system"
        case .midnight: "Midnight"
        case .light: "Light"
        case .eclipse: "Eclipse"
        case .paper: "Paper"
        }
    }

    public var fixedTheme: MXThemeID? {
        switch self {
        case .system: nil
        case .midnight: .midnight
        case .light: .light
        case .eclipse: .eclipse
        case .paper: .paper
        }
    }

    public func resolve(
        colorScheme: ColorScheme,
        darkChoice: MXThemeID = .midnight,
        lightChoice: MXThemeID = .light
    ) -> MXThemeID {
        if let fixedTheme { return fixedTheme }
        let dark = darkChoice.isDark ? darkChoice : .midnight
        let light = lightChoice.isDark ? .light : lightChoice
        return colorScheme == .dark ? dark : light
    }
}

public enum MXDensity: String, CaseIterable, Codable, Sendable {
    case compact
    case regular
    case comfortable

    public var displayName: String {
        switch self {
        case .compact: "Compact"
        case .regular: "Regular"
        case .comfortable: "Comfortable"
        }
    }

    public var twoLineHeight: CGFloat {
        switch self {
        case .compact: 56
        case .regular: 64
        case .comfortable: 72
        }
    }

    public var oneLineHeight: CGFloat {
        switch self {
        case .compact: 44
        case .regular: 48
        case .comfortable: 56
        }
    }

    public var avatarSize: CGFloat {
        switch self {
        case .compact: 28
        case .regular: 32
        case .comfortable: 36
        }
    }
}

public struct MXAccountColors: Sendable, Equatable {
    public let fill: Color
    public let ink: Color
}

public enum MXAccountSlot: String, CaseIterable, Codable, Sendable {
    case sky
    case amber
    case green
    case yellow
    case blue
    case vermilion
    case purple
    case slate

    public init(index: Int) {
        let all = Self.allCases
        let wrapped = ((index % all.count) + all.count) % all.count
        self = all[wrapped]
    }

    public static func resolve(_ value: String) -> MXAccountSlot {
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if let slot = MXAccountSlot(rawValue: trimmed) { return slot }
        return MXAccountSlot(index: Int(stableHash(value) % UInt32(allCases.count)))
    }

    static func stableHash(_ value: String) -> UInt32 {
        value.utf16.reduce(UInt32(7)) { accumulator, unit in
            accumulator &* 31 &+ UInt32(unit)
        }
    }

    public var darkColors: MXAccountColors {
        let ink = Color(mxHex: 0x0b1218)
        switch self {
        case .sky: return MXAccountColors(fill: Color(mxHex: 0x6cc0f0), ink: ink)
        case .amber: return MXAccountColors(fill: Color(mxHex: 0xe8a33d), ink: ink)
        case .green: return MXAccountColors(fill: Color(mxHex: 0x3fbf94), ink: ink)
        case .yellow: return MXAccountColors(fill: Color(mxHex: 0xe9dc5c), ink: ink)
        case .blue: return MXAccountColors(fill: Color(mxHex: 0x7aa6f5), ink: ink)
        case .vermilion: return MXAccountColors(fill: Color(mxHex: 0xf08a5d), ink: ink)
        case .purple: return MXAccountColors(fill: Color(mxHex: 0xd58fc0), ink: ink)
        case .slate: return MXAccountColors(fill: Color(mxHex: 0xa8b3bf), ink: ink)
        }
    }

    public var lightColors: MXAccountColors {
        let ink = Color(mxHex: 0xfdfeff)
        switch self {
        case .sky: return MXAccountColors(fill: Color(mxHex: 0x1f6fa8), ink: ink)
        case .amber: return MXAccountColors(fill: Color(mxHex: 0x8f5a00), ink: ink)
        case .green: return MXAccountColors(fill: Color(mxHex: 0x00785a), ink: ink)
        case .yellow: return MXAccountColors(fill: Color(mxHex: 0x6f6400), ink: ink)
        case .blue: return MXAccountColors(fill: Color(mxHex: 0x2f55b8), ink: ink)
        case .vermilion: return MXAccountColors(fill: Color(mxHex: 0xb3471b), ink: ink)
        case .purple: return MXAccountColors(fill: Color(mxHex: 0x9a4a84), ink: ink)
        case .slate: return MXAccountColors(fill: Color(mxHex: 0x56606b), ink: ink)
        }
    }
}

public struct MXTheme: Sendable, Equatable {
    public let id: MXThemeID
    public let isIncreasedContrast: Bool

    public let inkRoom: Color
    public let inkDesk: Color
    public let inkLamp: Color
    public let inkOverlay: Color
    public let inkFill: Color
    public let scrim: Color
    public let text1: Color
    public let text2: Color
    public let text3: Color
    public let signal: Color
    public let onSignal: Color
    public let signalSoft: Color
    public let cue: Color
    public let danger: Color
    public let ok: Color
    public let star: Color
    public let pending: Color
    public let ruleSoft: Color
    public let rule: Color
    public let ruleStrong: Color
    public let inputBorder: Color
    public let selection: Color
    public let overlayShadow: Color?

    public var isDark: Bool { id.isDark }

    public var preferredColorScheme: ColorScheme { isDark ? .dark : .light }

    public var neutralMarks: Bool { id == .paper }

    public var badgeBackground: Color { neutralMarks ? inkDesk : signal }

    public var badgeForeground: Color { neutralMarks ? text1 : onSignal }

    public func accountColors(for slot: MXAccountSlot) -> MXAccountColors {
        isDark ? slot.darkColors : slot.lightColors
    }

    public func tint(_ color: Color, percent: Double) -> Color {
        inkDesk.mix(with: color, by: percent, in: .perceptual)
    }

    public func increasedContrast() -> MXTheme {
        guard !isIncreasedContrast else { return self }
        let boost: (text2: UInt32, text3: UInt32, rule: UInt32, ruleStrong: UInt32, inputBorder: UInt32, inkFill: UInt32, signal: UInt32?) =
            switch id {
            case .midnight: (0xc1cedb, 0xb2bfcb, 0x53616e, 0x73818f, 0x73818f, 0x212d39, nil)
            case .light: (0x364b60, 0x394b5c, 0x92aab8, 0x768d9a, 0x677e8b, 0xdcf2ff, 0x006182)
            case .eclipse: (0xc4c4cb, 0xb5b5bc, 0x515057, 0x706f77, 0x706f77, 0x1f1e25, nil)
            case .paper: (0x4d473d, 0x4d473d, 0xada291, 0x908574, 0x817666, 0xf6ead7, 0xa1320e)
            }
        let rule = Color(mxHex: boost.rule)
        return MXTheme(
            id: id,
            isIncreasedContrast: true,
            inkRoom: inkRoom,
            inkDesk: inkDesk,
            inkLamp: inkLamp,
            inkOverlay: inkOverlay,
            inkFill: Color(mxHex: boost.inkFill),
            scrim: scrim,
            text1: text1,
            text2: Color(mxHex: boost.text2),
            text3: Color(mxHex: boost.text3),
            signal: boost.signal.map { Color(mxHex: $0) } ?? signal,
            onSignal: onSignal,
            signalSoft: signalSoft,
            cue: cue,
            danger: danger,
            ok: ok,
            star: star,
            pending: pending,
            ruleSoft: rule,
            rule: rule,
            ruleStrong: Color(mxHex: boost.ruleStrong),
            inputBorder: Color(mxHex: boost.inputBorder),
            selection: selection,
            overlayShadow: overlayShadow
        )
    }

    public static func theme(for id: MXThemeID) -> MXTheme {
        switch id {
        case .midnight: midnight
        case .light: light
        case .eclipse: eclipse
        case .paper: paper
        }
    }

    public static func resolve(
        mode: MXThemeMode,
        colorScheme: ColorScheme,
        contrast: ColorSchemeContrast,
        darkChoice: MXThemeID = .midnight,
        lightChoice: MXThemeID = .light
    ) -> MXTheme {
        let base = theme(for: mode.resolve(colorScheme: colorScheme, darkChoice: darkChoice, lightChoice: lightChoice))
        return contrast == .increased ? base.increasedContrast() : base
    }

    public static let midnight = MXTheme(
        id: .midnight,
        isIncreasedContrast: false,
        inkRoom: Color(mxHex: 0x070f18),
        inkDesk: Color(mxHex: 0x0d161f),
        inkLamp: Color(mxHex: 0x161f29),
        inkOverlay: Color(mxHex: 0x1f2933),
        inkFill: Color(mxHex: 0x1b2632),
        scrim: Color(mxHex: 0x04090f, alpha: 0.55),
        text1: Color(mxHex: 0xe3e9f0),
        text2: Color(mxHex: 0xa6b2bf),
        text3: Color(mxHex: 0x7f8f9f),
        signal: Color(mxHex: 0x5cd5fc),
        onSignal: Color(mxHex: 0x001a22),
        signalSoft: Color(mxHex: 0x013b4a),
        cue: Color(mxHex: 0xf8ca65),
        danger: Color(mxHex: 0xfd8a8b),
        ok: Color(mxHex: 0x69d7a1),
        star: Color(mxHex: 0xf8ca65),
        pending: Color(mxHex: 0xbaaaf8),
        ruleSoft: Color(mxHex: 0x1f2a35),
        rule: Color(mxHex: 0x2b3743),
        ruleStrong: Color(mxHex: 0x434f5b),
        inputBorder: Color(mxHex: 0x6b7885),
        selection: Color(mxHex: 0x1d2d39),
        overlayShadow: nil
    )

    public static let light = MXTheme(
        id: .light,
        isIncreasedContrast: false,
        inkRoom: Color(mxHex: 0xe9f0f5),
        inkDesk: Color(mxHex: 0xf4f9fc),
        inkLamp: Color(mxHex: 0xe6f0f6),
        inkOverlay: Color(mxHex: 0xfdfeff),
        inkFill: Color(mxHex: 0xe3f0f8),
        scrim: Color(mxHex: 0x10263b, alpha: 0.18),
        text1: Color(mxHex: 0x10263b),
        text2: Color(mxHex: 0x40566b),
        text3: Color(mxHex: 0x5b6d80),
        signal: Color(mxHex: 0x006f93),
        onSignal: Color(mxHex: 0xf4f9fc),
        signalSoft: Color(mxHex: 0xd9edf7),
        cue: Color(mxHex: 0x7a5400),
        danger: Color(mxHex: 0xb4242f),
        ok: Color(mxHex: 0x1f7a4d),
        star: Color(mxHex: 0xb07801),
        pending: Color(mxHex: 0x5b45c4),
        ruleSoft: Color(mxHex: 0xd8e5ed),
        rule: Color(mxHex: 0xc0cdd4),
        ruleStrong: Color(mxHex: 0xc0cdd4),
        inputBorder: Color(mxHex: 0x7c888f),
        selection: Color(mxHex: 0xd9edf7),
        overlayShadow: Color(mxHex: 0x10263b, alpha: 0.28)
    )

    public static let eclipse = MXTheme(
        id: .eclipse,
        isIncreasedContrast: false,
        inkRoom: Color(mxHex: 0x050508),
        inkDesk: Color(mxHex: 0x0a090e),
        inkLamp: Color(mxHex: 0x121217),
        inkOverlay: Color(mxHex: 0x1c1b20),
        inkFill: Color(mxHex: 0x19181e),
        scrim: Color(mxHex: 0x020203, alpha: 0.55),
        text1: Color(mxHex: 0xdadade),
        text2: Color(mxHex: 0xaaa9b0),
        text3: Color(mxHex: 0x85858e),
        signal: Color(mxHex: 0xed9ee5),
        onSignal: Color(mxHex: 0x200f1f),
        signalSoft: Color(mxHex: 0x391a37),
        cue: Color(mxHex: 0xf8ca65),
        danger: Color(mxHex: 0xfd8a8b),
        ok: Color(mxHex: 0x69d7a1),
        star: Color(mxHex: 0xf8ca65),
        pending: Color(mxHex: 0xbaaaf8),
        ruleSoft: Color(mxHex: 0x1c1c22),
        rule: Color(mxHex: 0x29282e),
        ruleStrong: Color(mxHex: 0x3f3f46),
        inputBorder: Color(mxHex: 0x67666e),
        selection: Color(mxHex: 0x221d26),
        overlayShadow: nil
    )

    public static let paper = MXTheme(
        id: .paper,
        isIncreasedContrast: false,
        inkRoom: Color(mxHex: 0xf0ece7),
        inkDesk: Color(mxHex: 0xf8f5f2),
        inkLamp: Color(mxHex: 0xf0ebe4),
        inkOverlay: Color(mxHex: 0xfcfcfb),
        inkFill: Color(mxHex: 0xf1ebe1),
        scrim: Color(mxHex: 0x28221a, alpha: 0.18),
        text1: Color(mxHex: 0x28221a),
        text2: Color(mxHex: 0x585147),
        text3: Color(mxHex: 0x70695f),
        signal: Color(mxHex: 0xaa3a18),
        onSignal: Color(mxHex: 0xf8f5f2),
        signalSoft: Color(mxHex: 0xfae0d9),
        cue: Color(mxHex: 0x7a5400),
        danger: Color(mxHex: 0xb4242f),
        ok: Color(mxHex: 0x1f7a4d),
        star: Color(mxHex: 0xb07801),
        pending: Color(mxHex: 0x5b45c4),
        ruleSoft: Color(mxHex: 0xe6dfd6),
        rule: Color(mxHex: 0xcec7be),
        ruleStrong: Color(mxHex: 0xcec7be),
        inputBorder: Color(mxHex: 0x89837a),
        selection: Color(mxHex: 0xfae0d9),
        overlayShadow: Color(mxHex: 0x10263b, alpha: 0.28)
    )

    public static let lightPageCanvas = Color(mxHex: 0xf8f5f2)
}

extension EnvironmentValues {
    @Entry public var mxTheme: MXTheme = .midnight
    @Entry public var mxDensity: MXDensity = .regular
    @Entry public var mxReaderFontOffset: Int = 0
    @Entry public var mxReduceMotionOverride: Bool? = nil

    public var mxReducesMotion: Bool {
        mxReduceMotionOverride ?? accessibilityReduceMotion
    }
}

public struct MXThemeRootModifier: ViewModifier {
    let mode: MXThemeMode
    let darkChoice: MXThemeID
    let lightChoice: MXThemeID
    let density: MXDensity
    let readerFontOffset: Int

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    public func body(content: Content) -> some View {
        let theme = MXTheme.resolve(
            mode: mode,
            colorScheme: colorScheme,
            contrast: contrast,
            darkChoice: darkChoice,
            lightChoice: lightChoice
        )
        content
            .environment(\.mxTheme, theme)
            .environment(\.mxDensity, density)
            .environment(\.mxReaderFontOffset, min(max(readerFontOffset, -2), 4))
            .tint(theme.signal)
            .preferredColorScheme(mode == .system ? nil : theme.preferredColorScheme)
    }
}

extension View {
    public func mxThemeRoot(
        mode: MXThemeMode,
        darkChoice: MXThemeID = .midnight,
        lightChoice: MXThemeID = .light,
        density: MXDensity = .regular,
        readerFontOffset: Int = 0
    ) -> some View {
        modifier(
            MXThemeRootModifier(
                mode: mode,
                darkChoice: darkChoice,
                lightChoice: lightChoice,
                density: density,
                readerFontOffset: readerFontOffset
            )
        )
    }
}
