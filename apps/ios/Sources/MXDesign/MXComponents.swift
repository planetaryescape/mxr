import SwiftUI
import UIKit

public enum MXInitials {
    public static func from(_ nameOrEmail: String) -> String {
        var cleaned = nameOrEmail
        if let open = cleaned.firstIndex(of: "<"), let close = cleaned.lastIndex(of: ">"), open < close {
            cleaned.removeSubrange(open...close)
        }
        cleaned = cleaned.replacingOccurrences(of: "\"", with: "").replacingOccurrences(of: "'", with: "")
        cleaned = cleaned.trimmingCharacters(in: .whitespacesAndNewlines)
        let words = cleaned
            .split(whereSeparator: { $0.isWhitespace || $0 == "." || $0 == "_" || $0 == "-" })
            .map(String.init)
        guard let first = words.first, let firstLetter = first.first else { return "?" }
        if words.count == 1 || cleaned.contains("@") { return String(firstLetter).uppercased() }
        guard let last = words.last, let lastLetter = last.first else { return String(firstLetter).uppercased() }
        return (String(firstLetter) + String(lastLetter)).uppercased()
    }
}

public struct MXAvatar: View {
    private let name: String
    private let size: CGFloat?
    private let slot: MXAccountSlot?

    @Environment(\.mxTheme) private var theme
    @Environment(\.mxDensity) private var density

    public init(name: String, size: CGFloat? = nil, slot: MXAccountSlot? = nil) {
        self.name = name
        self.size = size
        self.slot = slot
    }

    public var body: some View {
        let diameter = size ?? density.avatarSize
        let palette = slot ?? MXAccountSlot.resolve(name)
        let tone = theme.accountColors(for: palette).fill
        let ink = tone.mix(with: theme.text1, by: theme.isIncreasedContrast ? 0.55 : 0.18, in: .perceptual)
        Text(MXInitials.from(name))
            .mxFont(diameter >= 48 ? .display : diameter >= MXSpace.leadW ? .control : .meta, weight: 600, mono: false)
            .foregroundStyle(ink)
            .lineLimit(1)
            .minimumScaleFactor(0.5)
            .dynamicTypeSize(...DynamicTypeSize.xLarge)
            .padding(MXSpace.xxs)
            .frame(width: diameter, height: diameter)
            .background(Circle().fill(theme.tint(palette.darkColors.fill, percent: theme.isDark ? 0.32 : 0.23)))
            .accessibilityHidden(true)
    }
}

public struct MXAccountMark: View {
    private let tag: String
    private let slot: MXAccountSlot

    @Environment(\.mxTheme) private var theme

    public init(tag: String, slot: MXAccountSlot) {
        self.tag = tag
        self.slot = slot
    }

    public var body: some View {
        let colors = theme.accountColors(for: slot)
        Text(String(tag.prefix(3)))
            .mxFont(.meta, weight: 700)
            .foregroundStyle(colors.ink)
            .lineLimit(1)
            .fixedSize()
            .padding(.horizontal, 5)
            .frame(minWidth: MXSize.accountMarkHeight, minHeight: MXSize.accountMarkHeight)
            .background(RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous).fill(colors.fill))
    }
}

public struct MXLabelSquare: View {
    private let color: Color

    public init(_ color: Color) {
        self.color = color
    }

    public var body: some View {
        Rectangle()
            .fill(color)
            .frame(width: MXSize.labelSquare, height: MXSize.labelSquare)
            .accessibilityHidden(true)
    }
}

public enum MXTone: Sendable {
    case primary
    case secondary
    case faint
    case signal
    case cue
    case danger
    case ok
    case pending

    public func color(in theme: MXTheme) -> Color {
        switch self {
        case .primary: theme.text1
        case .secondary: theme.text2
        case .faint: theme.text3
        case .signal: theme.signal
        case .cue: theme.cue
        case .danger: theme.danger
        case .ok: theme.ok
        case .pending: theme.pending
        }
    }
}

public struct MXRowTime: View {
    private let text: String
    private let tone: MXTone

    @Environment(\.mxTheme) private var theme

    public init(_ text: String, tone: MXTone = .faint) {
        self.text = text
        self.tone = tone
    }

    public var body: some View {
        Text(text)
            .mxFont(.meta)
            .foregroundStyle(tone.color(in: theme))
            .lineLimit(1)
            .fixedSize()
    }
}

public struct MXRow<Lead: View, Trail: View>: View {
    private let primary: String
    private let secondary: String?
    private let isUnread: Bool
    private let isLit: Bool
    private let isSelected: Bool
    private let isNew: Bool
    private let count: Int?
    private let hasDraft: Bool
    private let primaryLineLimit: Int
    private let secondaryLineLimit: Int
    private let status: String?
    private let statusTone: MXTone
    private let leadWidth: CGFloat?
    private let leadAlignment: Alignment
    private let accessibilityText: String?
    private let lead: Lead
    private let trail: Trail

    @Environment(\.mxTheme) private var theme
    @Environment(\.mxDensity) private var density
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    public init(
        primary: String,
        secondary: String? = nil,
        isUnread: Bool = false,
        isLit: Bool = false,
        isSelected: Bool = false,
        isNew: Bool = false,
        count: Int? = nil,
        hasDraft: Bool = false,
        primaryLineLimit: Int = 1,
        secondaryLineLimit: Int = 1,
        status: String? = nil,
        statusTone: MXTone = .secondary,
        leadWidth: CGFloat? = MXSpace.leadW,
        leadAlignment: Alignment = .center,
        accessibilityLabel: String? = nil,
        @ViewBuilder lead: () -> Lead,
        @ViewBuilder trail: () -> Trail
    ) {
        self.primary = primary
        self.secondary = secondary
        self.isUnread = isUnread
        self.isLit = isLit
        self.isSelected = isSelected
        self.isNew = isNew
        self.count = count
        self.hasDraft = hasDraft
        self.primaryLineLimit = max(primaryLineLimit, 1)
        self.secondaryLineLimit = max(secondaryLineLimit, 1)
        self.status = status.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
        self.statusTone = statusTone
        self.leadWidth = leadWidth
        self.leadAlignment = leadAlignment
        self.accessibilityText = accessibilityLabel
        self.lead = lead()
        self.trail = trail()
    }

    public var body: some View {
        let axLayout = dynamicTypeSize.isAccessibilitySize
        let hasSecondary = secondary != nil || hasDraft || status != nil
        HStack(alignment: axLayout ? .top : .center, spacing: MXSpace.leadGap) {
            if let leadWidth {
                lead
                    .frame(width: leadWidth, alignment: leadAlignment)
            }
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                if axLayout {
                    primaryLine
                    HStack(spacing: MXSpace.s) { trail }
                } else {
                    HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                        primaryLine
                        Spacer(minLength: MXSpace.s)
                        trail
                    }
                }
                if hasSecondary {
                    secondaryLine
                }
            }
        }
        .padding(.horizontal, MXSpace.rowX)
        .padding(.vertical, axLayout ? MXSpace.m : MXSpace.xs)
        .frame(
            maxWidth: .infinity,
            minHeight: hasSecondary ? density.twoLineHeight : density.oneLineHeight,
            alignment: .leading
        )
        .background(background)
        .contentShape(Rectangle())
        .modifier(MXRowAccessibility(label: accessibilityText, isSelected: isSelected))
    }

    private var background: Color {
        if isSelected { return theme.selection }
        if isLit { return theme.inkLamp }
        return theme.inkLamp.opacity(0)
    }

    private var primaryLine: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(primary)
                .mxFont(isUnread ? .bodyStrong : .body)
                .foregroundStyle(isUnread ? theme.text1 : theme.text2)
                .lineLimit(dynamicTypeSize.isAccessibilitySize ? nil : primaryLineLimit)
                .truncationMode(.tail)
                .layoutPriority(1)
            if let count, count > 1 {
                Text("\(count)")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .fixedSize()
            }
            if isNew {
                Text("new")
                    .mxFont(.meta)
                    .foregroundStyle(theme.cue)
                    .fixedSize()
            }
        }
    }

    private var secondaryLine: some View {
        HStack(alignment: .firstTextBaseline, spacing: MXSpace.xs) {
            if hasDraft {
                Text("Draft:")
                    .mxFont(.meta)
                    .foregroundStyle(theme.signal)
                    .fixedSize()
            }
            if let status {
                Text(status)
                    .mxFont(.meta, weight: 600)
                    .foregroundStyle(statusTone.color(in: theme))
                    .lineLimit(1)
                    .fixedSize()
                if secondary != nil {
                    Text("·")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .accessibilityHidden(true)
                }
            }
            if let secondary {
                Text(secondary)
                    .mxFont(.body)
                    .foregroundStyle(isUnread ? theme.text1 : theme.text2)
                    .lineLimit(dynamicTypeSize.isAccessibilitySize ? max(secondaryLineLimit, 3) : secondaryLineLimit)
                    .truncationMode(.tail)
            }
        }
    }
}

extension MXRow where Trail == EmptyView {
    public init(
        primary: String,
        secondary: String? = nil,
        isUnread: Bool = false,
        isLit: Bool = false,
        isSelected: Bool = false,
        isNew: Bool = false,
        count: Int? = nil,
        hasDraft: Bool = false,
        primaryLineLimit: Int = 1,
        secondaryLineLimit: Int = 1,
        status: String? = nil,
        statusTone: MXTone = .secondary,
        leadWidth: CGFloat? = MXSpace.leadW,
        leadAlignment: Alignment = .center,
        accessibilityLabel: String? = nil,
        @ViewBuilder lead: () -> Lead
    ) {
        self.init(
            primary: primary,
            secondary: secondary,
            isUnread: isUnread,
            isLit: isLit,
            isSelected: isSelected,
            isNew: isNew,
            count: count,
            hasDraft: hasDraft,
            primaryLineLimit: primaryLineLimit,
            secondaryLineLimit: secondaryLineLimit,
            status: status,
            statusTone: statusTone,
            leadWidth: leadWidth,
            leadAlignment: leadAlignment,
            accessibilityLabel: accessibilityLabel,
            lead: lead,
            trail: { EmptyView() }
        )
    }
}

extension MXRow where Lead == EmptyView {
    public init(
        primary: String,
        secondary: String? = nil,
        isUnread: Bool = false,
        isLit: Bool = false,
        isSelected: Bool = false,
        isNew: Bool = false,
        count: Int? = nil,
        hasDraft: Bool = false,
        primaryLineLimit: Int = 1,
        secondaryLineLimit: Int = 1,
        accessibilityLabel: String? = nil,
        @ViewBuilder trail: () -> Trail
    ) {
        self.init(
            primary: primary,
            secondary: secondary,
            isUnread: isUnread,
            isLit: isLit,
            isSelected: isSelected,
            isNew: isNew,
            count: count,
            hasDraft: hasDraft,
            primaryLineLimit: primaryLineLimit,
            secondaryLineLimit: secondaryLineLimit,
            leadWidth: nil,
            accessibilityLabel: accessibilityLabel,
            lead: { EmptyView() },
            trail: trail
        )
    }
}

struct MXRowAccessibility: ViewModifier {
    let label: String?
    let isSelected: Bool

    func body(content: Content) -> some View {
        if let label {
            content
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(label))
                .accessibilityAddTraits(isSelected ? .isSelected : [])
        } else {
            content
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(isSelected ? .isSelected : [])
        }
    }
}

public struct MXRowButtonStyle: ButtonStyle {
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion

    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(configuration.isPressed ? theme.inkLamp : theme.inkLamp.opacity(0))
            .opacity(configuration.isPressed ? 0.72 : 1)
            .animation(configuration.isPressed || reduceMotion ? nil : MXMotion.easeOut(duration: MXMotion.fast), value: configuration.isPressed)
    }
}

extension ButtonStyle where Self == MXRowButtonStyle {
    public static var mxRow: MXRowButtonStyle { MXRowButtonStyle() }
}

public struct MXChangeLandingModifier: ViewModifier {
    let token: AnyHashable?

    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    @State private var visibility: Double = 0
    @State private var run = 0

    public func body(content: Content) -> some View {
        content
            .overlay(alignment: .bottom) {
                Rectangle()
                    .fill(theme.signal)
                    .frame(height: MXSize.landingLine)
                    .opacity(visibility)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
            .onAppear { if token != nil { land() } }
            .onChange(of: token) { _, next in
                if next != nil { land() }
            }
    }

    private func land() {
        run += 1
        let current = run
        visibility = 1
        if reduceMotion {
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(MXMotion.land))
                guard current == run else { return }
                withAnimation(.linear(duration: MXMotion.fast)) { visibility = 0 }
            }
        } else {
            withAnimation(MXMotion.easeOut(duration: MXMotion.land)) { visibility = 0 }
        }
    }
}

extension View {
    public func mxChangeLanding(_ token: AnyHashable?) -> some View {
        modifier(MXChangeLandingModifier(token: token))
    }
}

public struct MXCheckbox: View {
    private let isChecked: Bool
    private let isOverdue: Bool
    private let label: String
    private let action: () -> Void

    @Environment(\.mxTheme) private var theme

    public init(isChecked: Bool, isOverdue: Bool = false, label: String, action: @escaping () -> Void) {
        self.isChecked = isChecked
        self.isOverdue = isOverdue
        self.label = label
        self.action = action
    }

    public var body: some View {
        Button {
            if !isChecked { MXHaptics.shared.todoTick() }
            action()
        } label: {
            ZStack {
                Circle()
                    .strokeBorder(isOverdue ? theme.danger.opacity(0.7) : theme.inputBorder, lineWidth: 1.5)
                    .opacity(isChecked ? 0 : 1)
                Circle()
                    .fill(theme.signal)
                    .opacity(isChecked ? 1 : 0)
                MXGlyph.check.image
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(theme.onSignal)
                    .opacity(isChecked ? 1 : 0)
            }
            .frame(width: MXSize.checkbox, height: MXSize.checkbox)
            .frame(width: MXHit.min, height: MXHit.min)
            .contentShape(Rectangle())
            .animation(MXMotion.easeOut(duration: MXMotion.fast), value: isChecked)
        }
        .buttonStyle(.plain)
        .onAppear { MXHaptics.shared.prepareTick() }
        .accessibilityLabel(Text(label))
        .accessibilityAddTraits(isChecked ? .isSelected : [])
    }
}

public struct MXSectionHeader: View {
    private let title: String
    private let detail: String?
    private let tone: MXTone
    private let isFolded: Bool?
    private let onToggle: (() -> Void)?

    @Environment(\.mxTheme) private var theme

    public init(_ title: String, detail: String? = nil, tone: MXTone = .faint, isFolded: Bool? = nil, onToggle: (() -> Void)? = nil) {
        self.title = title
        self.detail = detail
        self.tone = tone
        self.isFolded = isFolded
        self.onToggle = onToggle
    }

    public init(_ title: String, count: Int, tone: MXTone = .faint, isFolded: Bool? = nil, onToggle: (() -> Void)? = nil) {
        self.init(title, detail: "\(count)", tone: tone, isFolded: isFolded, onToggle: onToggle)
    }

    public var body: some View {
        if let onToggle {
            Button(action: onToggle) {
                label
                    .frame(minHeight: MXHit.min)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.mxRow)
            .padding(.top, MXSpace.l)
            .accessibilityValue(Text(isFolded == true ? "Folded" : "Open"))
            .accessibilityAddTraits(.isHeader)
        } else {
            label
                .padding(.top, MXSpace.section)
                .padding(.bottom, MXSpace.eyebrowBelow)
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isHeader)
        }
    }

    private var label: some View {
        HStack(alignment: .firstTextBaseline, spacing: MXSpace.xs) {
            Text(title)
                .mxFont(.eyebrow)
                .foregroundStyle(tone.color(in: theme))
            if let detail {
                Text("· \(detail)")
                    .mxFont(.eyebrow)
                    .foregroundStyle(theme.text3)
            }
            Spacer(minLength: MXSpace.s)
            if let isFolded {
                MXIcon(isFolded ? .chevronRight : .chevronDown, size: .meta)
                    .foregroundStyle(theme.text3)
                    .accessibilityHidden(true)
            }
        }
        .padding(.horizontal, MXSpace.rowX)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

public struct MXHairline: View {
    private let strong: Bool

    @Environment(\.mxTheme) private var theme
    @Environment(\.displayScale) private var displayScale

    public init(strong: Bool = false) {
        self.strong = strong
    }

    public var body: some View {
        Rectangle()
            .fill(strong ? theme.rule : theme.ruleSoft)
            .frame(height: 1 / max(displayScale, 1))
            .frame(maxWidth: .infinity)
            .accessibilityHidden(true)
    }
}

public struct MXPrimaryButtonStyle: ButtonStyle {
    let fullWidth: Bool

    @Environment(\.mxTheme) private var theme
    @Environment(\.isEnabled) private var isEnabled

    public init(fullWidth: Bool = false) {
        self.fullWidth = fullWidth
    }

    public func makeBody(configuration: Configuration) -> some View {
        let shape = Capsule(style: .continuous)
        return configuration.label
            .mxFont(.control, weight: 600)
            .foregroundStyle(isEnabled ? theme.onSignal : theme.text3)
            .padding(.horizontal, MXSpace.l)
            .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: 48)
            .background(
                shape.fill(isEnabled ? theme.signal.opacity(configuration.isPressed ? 0.85 : 1) : theme.inkFill)
            )
            .overlay(
                shape.strokeBorder(isEnabled ? Color.clear : theme.rule, lineWidth: 1)
            )
            .contentShape(Rectangle())
    }
}

public struct MXSecondaryButtonStyle: ButtonStyle {
    let fullWidth: Bool
    let tone: MXTone

    @Environment(\.mxTheme) private var theme
    @Environment(\.isEnabled) private var isEnabled

    public init(fullWidth: Bool = false, tone: MXTone = .primary) {
        self.fullWidth = fullWidth
        self.tone = tone
    }

    public func makeBody(configuration: Configuration) -> some View {
        let border = tone == .danger ? theme.tint(theme.danger, percent: 0.5) : theme.rule
        configuration.label
            .mxFont(.control)
            .foregroundStyle(tone.color(in: theme))
            .padding(.horizontal, MXSpace.l)
            .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: 48)
            .background(
                Capsule(style: .continuous)
                    .fill(configuration.isPressed ? theme.inkLamp : theme.inkLamp.opacity(0))
            )
            .overlay(
                Capsule(style: .continuous)
                    .strokeBorder(border, lineWidth: 1)
            )
            .opacity(isEnabled ? 1 : 0.5)
            .contentShape(Rectangle())
    }
}

public struct MXQuietButtonStyle: ButtonStyle {
    let tone: MXTone

    @Environment(\.mxTheme) private var theme
    @Environment(\.isEnabled) private var isEnabled

    public init(tone: MXTone = .signal) {
        self.tone = tone
    }

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .mxFont(.control)
            .foregroundStyle(tone.color(in: theme))
            .padding(.horizontal, MXSpace.s)
            .frame(minWidth: MXHit.min, minHeight: MXHit.min)
            .background(
                RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                    .fill(configuration.isPressed ? theme.inkLamp : theme.inkLamp.opacity(0))
            )
            .opacity(isEnabled ? 1 : 0.5)
            .contentShape(Rectangle())
    }
}

extension ButtonStyle where Self == MXPrimaryButtonStyle {
    public static var mxPrimary: MXPrimaryButtonStyle { MXPrimaryButtonStyle() }
    public static var mxPrimaryFullWidth: MXPrimaryButtonStyle { MXPrimaryButtonStyle(fullWidth: true) }
}

extension ButtonStyle where Self == MXSecondaryButtonStyle {
    public static var mxSecondary: MXSecondaryButtonStyle { MXSecondaryButtonStyle() }
    public static var mxDestructive: MXSecondaryButtonStyle { MXSecondaryButtonStyle(tone: .danger) }
}

extension ButtonStyle where Self == MXQuietButtonStyle {
    public static var mxQuiet: MXQuietButtonStyle { MXQuietButtonStyle() }
}

struct MXButtonLabel: View {
    let title: String
    let glyph: MXGlyph?

    var body: some View {
        HStack(spacing: MXSpace.s) {
            if let glyph {
                MXIcon(glyph, size: .row)
                    .accessibilityHidden(true)
            }
            Text(title)
                .lineLimit(1)
        }
    }
}

public struct MXPrimaryButton: View {
    private let title: String
    private let glyph: MXGlyph?
    private let fullWidth: Bool
    private let action: () -> Void

    public init(_ title: String, glyph: MXGlyph? = nil, fullWidth: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.glyph = glyph
        self.fullWidth = fullWidth
        self.action = action
    }

    public var body: some View {
        Button(action: action) { MXButtonLabel(title: title, glyph: glyph) }
            .buttonStyle(MXPrimaryButtonStyle(fullWidth: fullWidth))
    }
}

public struct MXSecondaryButton: View {
    private let title: String
    private let glyph: MXGlyph?
    private let fullWidth: Bool
    private let action: () -> Void

    public init(_ title: String, glyph: MXGlyph? = nil, fullWidth: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.glyph = glyph
        self.fullWidth = fullWidth
        self.action = action
    }

    public var body: some View {
        Button(action: action) { MXButtonLabel(title: title, glyph: glyph) }
            .buttonStyle(MXSecondaryButtonStyle(fullWidth: fullWidth))
    }
}

public struct MXQuietButton: View {
    private let title: String
    private let glyph: MXGlyph?
    private let tone: MXTone
    private let action: () -> Void

    public init(_ title: String, glyph: MXGlyph? = nil, tone: MXTone = .signal, action: @escaping () -> Void) {
        self.title = title
        self.glyph = glyph
        self.tone = tone
        self.action = action
    }

    public var body: some View {
        Button(action: action) { MXButtonLabel(title: title, glyph: glyph) }
            .buttonStyle(MXQuietButtonStyle(tone: tone))
    }
}

public struct MXDestructiveButton: View {
    private let title: String
    private let glyph: MXGlyph?
    private let fullWidth: Bool
    private let action: () -> Void

    public init(_ title: String, glyph: MXGlyph? = nil, fullWidth: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.glyph = glyph
        self.fullWidth = fullWidth
        self.action = action
    }

    public var body: some View {
        Button(role: .destructive, action: action) { MXButtonLabel(title: title, glyph: glyph) }
            .buttonStyle(MXSecondaryButtonStyle(fullWidth: fullWidth, tone: .danger))
    }
}

public struct MXSegment<Value: Hashable>: Identifiable {
    public let value: Value
    public let title: String

    public var id: Value { value }

    public init(_ value: Value, title: String) {
        self.value = value
        self.title = title
    }
}

public struct MXSegmentedControl<Value: Hashable>: View {
    @Binding private var selection: Value
    private let segments: [MXSegment<Value>]

    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    @Namespace private var namespace

    public init(selection: Binding<Value>, segments: [MXSegment<Value>]) {
        _selection = selection
        self.segments = segments
    }

    public var body: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(spacing: MXSpace.xxs))
            : AnyLayout(HStackLayout(spacing: MXSpace.xxs))
        layout {
            ForEach(segments) { segment in
                let isSelected = segment.value == selection
                Button {
                    guard segment.value != selection else { return }
                    withAnimation(reduceMotion ? .linear(duration: MXMotion.fast) : MXMotion.easeOut(duration: MXMotion.fast)) {
                        selection = segment.value
                    }
                } label: {
                    Text(segment.title)
                        .mxFont(.control, weight: isSelected ? 600 : 500)
                        .foregroundStyle(isSelected ? theme.text1 : theme.text2)
                        .lineLimit(typeSize.isAccessibilitySize ? nil : 2)
                        .minimumScaleFactor(0.8)
                        .padding(.horizontal, MXSpace.s)
                        .frame(maxWidth: .infinity, minHeight: MXHit.min)
                        .background {
                            if isSelected {
                                RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                                    .fill(theme.inkDesk)
                                    .matchedGeometryEffect(id: "selection", in: namespace)
                            }
                        }
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            }
        }
        .padding(MXSpace.xs)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.control + MXSpace.xs, style: .continuous)
                .fill(theme.inkFill)
        )
    }
}

public struct MXFilterChip: View {
    private let title: String
    private let isOn: Bool
    private let glyph: MXGlyph?
    private let action: () -> Void

    @Environment(\.mxTheme) private var theme

    public init(_ title: String, isOn: Bool, glyph: MXGlyph? = nil, action: @escaping () -> Void) {
        self.title = title
        self.isOn = isOn
        self.glyph = glyph
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            MXFilterChipLabel(title: title, isOn: isOn, glyph: glyph)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

public struct MXFilterChipLabel: View {
    let title: String
    let isOn: Bool
    let glyph: MXGlyph?

    @Environment(\.mxTheme) private var theme

    public init(title: String, isOn: Bool, glyph: MXGlyph? = nil) {
        self.title = title
        self.isOn = isOn
        self.glyph = glyph
    }

    public var body: some View {
        HStack(spacing: MXSpace.xs) {
            Text(title)
                .mxFont(.control)
                .lineLimit(1)
            if let glyph {
                MXIcon(glyph, size: .meta)
                    .accessibilityHidden(true)
            }
        }
        .foregroundStyle(isOn ? theme.text1 : theme.text2)
        .padding(.horizontal, MXSpace.m)
        .frame(minHeight: MXSize.chipHeight)
        .background(
            RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                .fill(isOn ? theme.signalSoft : theme.signalSoft.opacity(0))
        )
        .overlay(
            RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                .strokeBorder(isOn ? theme.signalSoft : theme.rule, lineWidth: 1)
        )
        .frame(minHeight: MXHit.min)
        .contentShape(Rectangle())
    }
}

public enum MXFreshnessState: Sendable, Equatable {
    case live(lastArrival: String)
    case syncing
    case pending(lastArrival: String, changes: Int)
    case offline(showing: String)
    case failing

    public var text: String {
        switch self {
        case .live(let lastArrival): lastArrival
        case .syncing: "Syncing"
        case .pending(let lastArrival, let changes):
            "\(lastArrival) · \(changes) \(changes == 1 ? "change" : "changes") waiting"
        case .offline(let showing): "Offline · showing \(showing)"
        case .failing: "Sync failed"
        }
    }
}

public enum MXDotStyle: Sendable {
    case filled
    case hollow
}

public struct MXLiveDot: View {
    private let tone: MXTone
    private let style: MXDotStyle
    private let pulses: Bool

    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    @State private var dimmed = false

    public init(tone: MXTone = .signal, style: MXDotStyle = .filled, pulses: Bool = false) {
        self.tone = tone
        self.style = style
        self.pulses = pulses
    }

    public var body: some View {
        let color = tone.color(in: theme)
        Group {
            switch style {
            case .filled: Circle().fill(color)
            case .hollow: Circle().strokeBorder(color, lineWidth: 1.25)
            }
        }
        .frame(width: MXSize.liveDot, height: MXSize.liveDot)
        .opacity(pulses && !reduceMotion && dimmed ? 0.4 : 1)
        .onAppear(perform: startPulse)
        .onChange(of: pulses) { startPulse() }
        .onChange(of: reduceMotion) { startPulse() }
        .accessibilityHidden(true)
    }

    private func startPulse() {
        guard pulses, !reduceMotion else {
            var transaction = Transaction()
            transaction.disablesAnimations = true
            withTransaction(transaction) { dimmed = false }
            return
        }
        withAnimation(.easeInOut(duration: MXMotion.pulse / 2).repeatForever(autoreverses: true)) {
            dimmed = true
        }
    }
}

public struct MXFreshnessSubtitle: View {
    private let state: MXFreshnessState
    private let detail: String?
    private let onRetry: (() -> Void)?

    @Environment(\.mxTheme) private var theme

    public init(_ state: MXFreshnessState, detail: String? = nil, onRetry: (() -> Void)? = nil) {
        self.state = state
        self.detail = detail
        self.onRetry = onRetry
    }

    public var body: some View {
        HStack(alignment: .center, spacing: 6) {
            dot
            Text(state.text)
                .foregroundStyle(state == .failing ? theme.danger : theme.text2)
                .fixedSize(horizontal: false, vertical: true)
            if let detail, state != .failing {
                Text("· \(detail)")
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if state == .failing, let onRetry {
                Text("·").foregroundStyle(theme.text3)
                Button("Retry", action: onRetry)
                    .buttonStyle(.plain)
                    .foregroundStyle(theme.signal)
                    .frame(minHeight: MXHit.min)
                    .contentShape(Rectangle())
            }
        }
        .mxFont(.meta)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var dot: some View {
        switch state {
        case .live: MXLiveDot(tone: .signal)
        case .syncing: MXLiveDot(tone: .signal, pulses: true)
        case .pending: MXLiveDot(tone: .pending)
        case .offline: MXLiveDot(tone: .faint, style: .hollow)
        case .failing: MXLiveDot(tone: .danger)
        }
    }
}

public struct MXRootPageHeader: View {
    private let title: String
    private let freshness: MXFreshnessState
    private let detail: String?
    private let onTapFreshness: () -> Void
    private let onRetry: (() -> Void)?
    private let accent: Color?

    @Environment(\.mxTheme) private var theme

    public init(
        title: String,
        freshness: MXFreshnessState,
        detail: String? = nil,
        accent: Color? = nil,
        onTapFreshness: @escaping () -> Void,
        onRetry: (() -> Void)? = nil
    ) {
        self.title = title
        self.freshness = freshness
        self.detail = detail
        self.accent = accent
        self.onTapFreshness = onTapFreshness
        self.onRetry = onRetry
    }

    public var body: some View {
        Group {
            if detail == nil {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: MXSpace.m) {
                        heading.fixedSize()
                        Spacer(minLength: 0)
                        status.fixedSize()
                    }
                    stackedHeader
                }
            } else {
                stackedHeader
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.xs)
        .padding(.bottom, MXSpace.s)
    }

    private var heading: some View {
        HStack(spacing: MXSpace.s) {
            if let accent {
                MXLabelSquare(accent)
                    .accessibilityHidden(true)
            }
            Text(title)
                .mxFont(.largeTitle)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
        }
    }

    private var stackedHeader: some View {
        VStack(alignment: .leading, spacing: 0) {
            heading
            status
        }
    }

    private var status: some View {
        HStack(spacing: MXSpace.s) {
            Button(action: onTapFreshness) {
                MXFreshnessSubtitle(freshness, detail: detail)
                    .frame(minWidth: MXHit.min, minHeight: MXHit.min, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Shows sync status")
            if freshness == .failing, let onRetry {
                Button("Retry", action: onRetry)
                    .buttonStyle(.plain)
                    .mxFont(.meta)
                    .foregroundStyle(theme.signal)
                    .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                    .contentShape(Rectangle())
            }
        }
    }
}

public struct MXOfflineBanner: View {
    private let message: String

    @Environment(\.mxTheme) private var theme

    public init(_ message: String) {
        self.message = message
    }

    public var body: some View {
        VStack(spacing: 0) {
            Text(message)
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.s)
            MXHairline()
        }
        .background(theme.inkRoom)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.updatesFrequently)
    }
}

extension View {
    public func mxOfflineBanner(_ message: String?) -> some View {
        safeAreaInset(edge: .top, spacing: 0) {
            if let message {
                MXOfflineBanner(message)
                    .transition(.opacity)
            }
        }
        .animation(MXMotion.easeOut(duration: MXMotion.fast), value: message)
    }

    public func mxOverlayShadow() -> some View {
        modifier(MXOverlayShadowModifier())
    }
}

struct MXOverlayShadowModifier: ViewModifier {
    @Environment(\.mxTheme) private var theme

    func body(content: Content) -> some View {
        if let shadow = theme.overlayShadow {
            content.shadow(color: shadow, radius: 16, x: 0, y: 12)
        } else {
            content
        }
    }
}

public struct MXToastCountdown: Sendable {
    public let startedAt: Date
    public let window: TimeInterval
    public let label: @Sendable (Int) -> String

    public init(startedAt: Date = .now, window: TimeInterval, label: @escaping @Sendable (Int) -> String) {
        self.startedAt = startedAt
        self.window = window
        self.label = label
    }
}

public struct MXToast: Identifiable, Sendable, Equatable {
    public let id: UUID
    public let message: String
    public let glyph: MXGlyph
    public let undoTitle: String?
    public let countdown: MXToastCountdown?

    public init(
        id: UUID = UUID(),
        message: String,
        glyph: MXGlyph,
        undoTitle: String? = "Undo",
        countdown: MXToastCountdown? = nil
    ) {
        self.id = id
        self.message = message
        self.glyph = glyph
        self.undoTitle = undoTitle
        self.countdown = countdown
    }

    public var offersUndo: Bool { undoTitle != nil }

    public var visibleDuration: TimeInterval {
        let base: TimeInterval = offersUndo ? 8 : 5
        return max(base, countdown?.window ?? 0)
    }

    public static func == (lhs: MXToast, rhs: MXToast) -> Bool {
        lhs.id == rhs.id
    }
}

public struct MXUndoToast: View {
    private let toast: MXToast
    private let onUndo: () -> Void
    private let onDismiss: () -> Void

    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion

    public init(_ toast: MXToast, onUndo: @escaping () -> Void, onDismiss: @escaping () -> Void) {
        self.toast = toast
        self.onUndo = onUndo
        self.onDismiss = onDismiss
    }

    public var body: some View {
        HStack(spacing: MXSpace.m) {
            MXIcon(toast.glyph, size: .row)
                .foregroundStyle(theme.text2)
                .accessibilityHidden(true)
            message
                .mxFont(.body)
                .foregroundStyle(theme.text1)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let undoTitle = toast.undoTitle {
                Button(undoTitle, action: undo)
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
            }
        }
        .padding(.leading, MXSpace.l)
        .padding(.trailing, MXSpace.xs)
        .frame(maxWidth: .infinity, minHeight: MXSize.toastHeight)
        .background(theme.inkOverlay)
        .overlay(alignment: .bottomLeading) { drain }
        .mxOverlayShadow()
        .gesture(
            DragGesture(minimumDistance: 12).onEnded { value in
                if value.translation.height > 24 { onDismiss() }
            }
        )
        .accessibilityElement(children: .combine)
        .accessibilityAction(named: Text(toast.undoTitle ?? "Undo")) {
            if toast.offersUndo { undo() }
        }
        .task(id: toast.id) {
            AccessibilityNotification.Announcement(toast.message).post()
            try? await Task.sleep(for: .seconds(toast.visibleDuration))
            guard !Task.isCancelled else { return }
            onDismiss()
        }
    }

    @ViewBuilder
    private var message: some View {
        if let countdown = toast.countdown {
            TimelineView(.periodic(from: countdown.startedAt, by: 1)) { context in
                let remaining = max(Int((countdown.window - context.date.timeIntervalSince(countdown.startedAt)).rounded(.up)), 0)
                Text(countdown.label(remaining))
            }
        } else {
            Text(toast.message)
        }
    }

    @ViewBuilder
    private var drain: some View {
        if let countdown = toast.countdown, !reduceMotion, countdown.window > 0 {
            TimelineView(.animation) { context in
                let elapsed = context.date.timeIntervalSince(countdown.startedAt)
                let remaining = min(max(1 - elapsed / countdown.window, 0), 1)
                GeometryReader { proxy in
                    Rectangle()
                        .fill(theme.signal)
                        .frame(width: proxy.size.width * remaining, height: MXSize.progressLine)
                        .frame(maxHeight: .infinity, alignment: .bottom)
                }
            }
            .frame(height: MXSize.progressLine)
            .accessibilityHidden(true)
        }
    }

    private func undo() {
        MXHaptics.shared.undo()
        onUndo()
    }
}

struct MXUndoToastHost: ViewModifier {
    @Binding var toast: MXToast?
    let bottomPadding: CGFloat
    let onUndo: (MXToast) -> Void

    @Environment(\.mxReducesMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content.overlay(alignment: .bottom) {
            ZStack {
                if let current = toast {
                    MXUndoToast(current) {
                        onUndo(current)
                        dismiss(current)
                    } onDismiss: {
                        dismiss(current)
                    }
                    .id(current.id)
                    .transition(
                        reduceMotion
                            ? .opacity
                            : .opacity.combined(with: .offset(y: MXMotion.riseDistance))
                    )
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.bottom, bottomPadding)
            .animation(MXMotion.easeOut(duration: MXMotion.fast), value: toast)
        }
    }

    private func dismiss(_ current: MXToast) {
        if toast?.id == current.id { toast = nil }
    }
}

extension View {
    public func mxUndoToast(
        _ toast: Binding<MXToast?>,
        bottomPadding: CGFloat = MXSpace.toastGap,
        onUndo: @escaping (MXToast) -> Void
    ) -> some View {
        modifier(MXUndoToastHost(toast: toast, bottomPadding: bottomPadding, onUndo: onUndo))
    }
}

public struct MXProofItem: Identifiable, Sendable, Hashable {
    public let id: String
    public let primary: String
    public let secondary: String?
    public let trailing: String?

    public init(id: String, primary: String, secondary: String? = nil, trailing: String? = nil) {
        self.id = id
        self.primary = primary
        self.secondary = secondary
        self.trailing = trailing
    }
}

public struct MXProofSheet: View {
    private let title: String
    private let explanation: String?
    private let items: [MXProofItem]
    private let totalCount: Int
    private let applyTitle: String
    private let isApplying: Bool
    private let collapsedCount: Int
    private let onApply: () -> Void
    private let onCancel: () -> Void

    @Environment(\.mxTheme) private var theme
    @State private var isExpanded = false

    public init(
        title: String,
        explanation: String? = nil,
        items: [MXProofItem],
        totalCount: Int? = nil,
        applyTitle: String,
        isApplying: Bool = false,
        collapsedCount: Int = 3,
        onApply: @escaping () -> Void,
        onCancel: @escaping () -> Void
    ) {
        self.title = title
        self.explanation = explanation
        self.items = items
        self.totalCount = max(totalCount ?? items.count, items.count)
        self.applyTitle = applyTitle
        self.isApplying = isApplying
        self.collapsedCount = max(collapsedCount, 1)
        self.onApply = onApply
        self.onCancel = onCancel
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: MXSpace.s) {
                Text(title)
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)
                    .accessibilityAddTraits(.isHeader)
                if let explanation {
                    Text(explanation)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.xl)
            .padding(.bottom, MXSpace.l)
            MXHairline()
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(visibleItems) { item in
                        proofRow(item)
                    }
                    if hiddenCount > 0 {
                        Button {
                            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) { isExpanded = true }
                        } label: {
                            HStack {
                                Text("… \(hiddenCount) more")
                                    .mxFont(.body)
                                    .foregroundStyle(theme.text2)
                                Spacer()
                                MXIcon(.chevronRight, size: .meta)
                                    .foregroundStyle(theme.text3)
                                    .accessibilityHidden(true)
                            }
                            .padding(.horizontal, MXSpace.pageX)
                            .frame(minHeight: MXHit.min)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.mxRow)
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            MXHairline()
            VStack(spacing: MXSpace.s) {
                Button(action: onApply) {
                    HStack(spacing: MXSpace.s) {
                        if isApplying {
                            ProgressView().tint(theme.onSignal)
                        }
                        Text(applyTitle)
                    }
                }
                .buttonStyle(.mxPrimaryFullWidth)
                .disabled(isApplying)
                Button("Cancel", action: onCancel)
                    .buttonStyle(MXQuietButtonStyle(tone: .secondary))
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.l)
        }
        .background(theme.inkOverlay)
        .presentationDetents([.medium, .large])
        .presentationBackground(theme.inkOverlay)
        .presentationDragIndicator(.visible)
    }

    private var visibleItems: [MXProofItem] {
        isExpanded ? items : Array(items.prefix(collapsedCount))
    }

    private var hiddenCount: Int {
        totalCount - visibleItems.count
    }

    private func proofRow(_ item: MXProofItem) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: MXSpace.m) {
            Text(item.primary)
                .mxFont(.body)
                .foregroundStyle(theme.text1)
                .lineLimit(1)
                .frame(maxWidth: 120, alignment: .leading)
            if let secondary = item.secondary {
                Text(secondary)
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                Spacer(minLength: 0)
            }
            if let trailing = item.trailing {
                MXRowTime(trailing)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .frame(minHeight: MXHit.min)
        .accessibilityElement(children: .combine)
    }
}

public struct MXWhyHereLine: View {
    private let modeGlyph: MXGlyph
    private let reason: String
    private let status: String?
    private let details: String?
    private let onMoveEmail: (() -> Void)?
    private let onMoveSender: (() -> Void)?

    @Environment(\.mxTheme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var showsDetails = false

    public init(
        modeGlyph: MXGlyph,
        reason: String,
        status: String? = nil,
        details: String? = nil,
        onMoveEmail: (() -> Void)? = nil,
        onMoveSender: (() -> Void)? = nil
    ) {
        self.modeGlyph = modeGlyph
        self.reason = reason
        self.status = status
        self.details = details
        self.onMoveEmail = onMoveEmail
        self.onMoveSender = onMoveSender
    }

    public nonisolated static func cleanReason(_ raw: String) -> String {
        var text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        while true {
            let lowered = text.lowercased()
            if lowered.hasPrefix("here because:") {
                text = String(text.dropFirst("here because:".count)).trimmingCharacters(in: .whitespacesAndNewlines)
            } else if lowered.hasPrefix("here because ") {
                text = String(text.dropFirst("here because ".count)).trimmingCharacters(in: .whitespacesAndNewlines)
            } else {
                break
            }
        }
        return text
    }

    nonisolated static func displayReason(_ raw: String) -> String {
        let text = cleanReason(raw)
        return text.prefix(1).uppercased() + text.dropFirst()
    }

    public var body: some View {
        let phrase = Self.displayReason(reason)
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: MXSpace.xs))
            : AnyLayout(HStackLayout(spacing: MXSpace.s))
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            layout {
                if !phrase.isEmpty {
                    HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                        MXIcon(modeGlyph, size: .meta)
                            .accessibilityHidden(true)
                        Text(phrase)
                            .mxFont(.meta)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .foregroundStyle(theme.text2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel("Why it’s here. \(phrase)")
                }
                moveButton
            }
            if status != nil || details != nil {
                HStack(spacing: MXSpace.xs) {
                    if let status {
                        Text(status)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                    }
                    if details != nil {
                        Button {
                            withAnimation(MXMotion.fade) { showsDetails.toggle() }
                        } label: {
                            HStack(spacing: MXSpace.xxs) {
                                Text("Details")
                                MXIcon(showsDetails ? .chevronDown : .chevronRight, size: .meta)
                                    .accessibilityHidden(true)
                            }
                            .mxFont(.meta)
                        }
                        .buttonStyle(MXQuietButtonStyle(tone: .secondary))
                        .accessibilityValue(Text(showsDetails ? "Shown" : "Hidden"))
                    }
                }
            }
            if showsDetails, let details {
                Text(details)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private var moveButton: some View {
        if let onMoveEmail, let onMoveSender {
            Menu {
                Button("Move email…", action: onMoveEmail)
                Button("Move sender…", action: onMoveSender)
            } label: {
                Text("Move")
                    .mxFont(.control)
                    .foregroundStyle(theme.signal)
                    .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                    .contentShape(Rectangle())
            } primaryAction: {
                onMoveEmail()
            }
            .fixedSize()
            .accessibilityLabel("Move email")
            .accessibilityHint("Long press to move mail from this sender")
            .accessibilityAction(named: "Move sender", onMoveSender)
        } else if let onMoveEmail {
            MXQuietButton("Move email…", action: onMoveEmail)
        } else if let onMoveSender {
            MXQuietButton("Move sender…", action: onMoveSender)
        }
    }
}

public struct MXModelMark: View {
    public enum Location: Sendable {
        case local
        case cloud
    }

    private let location: Location

    @Environment(\.mxTheme) private var theme

    public init(_ location: Location) {
        self.location = location
    }

    public var body: some View {
        Text(location == .local ? "Made on your computer" : "Made in the cloud")
            .mxFont(.meta)
            .foregroundStyle(theme.text3)
    }
}

public struct MXEmptyStateAction {
    public let title: String
    public let glyph: MXGlyph?
    public let perform: () -> Void

    public init(_ title: String, glyph: MXGlyph? = nil, perform: @escaping () -> Void) {
        self.title = title
        self.glyph = glyph
        self.perform = perform
    }
}

public struct MXEmptyState: View {
    private let title: String
    private let next: String?
    private let lowTidePlace: String?
    private let lowTideSize: MXLowTideSize
    private let action: MXEmptyStateAction?

    @Environment(\.mxTheme) private var theme
    @State private var showsTide: Bool?

    public init(
        title: String,
        next: String? = nil,
        lowTidePlace: String? = nil,
        lowTideSize: MXLowTideSize = .full,
        action: MXEmptyStateAction? = nil
    ) {
        self.title = title
        self.next = next
        self.lowTidePlace = lowTidePlace
        self.lowTideSize = lowTideSize
        self.action = action
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.l) {
            if showsTide == true {
                MXLowTide(size: lowTideSize)
            }
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text(title)
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)
                if let next {
                    Text(next)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.updatesFrequently)
            if let action {
                MXPrimaryButton(action.title, glyph: action.glyph, action: action.perform)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.xl)
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .onAppear {
            guard showsTide == nil else { return }
            showsTide = lowTidePlace.map { MXLowTideMemory.claim($0) } ?? false
        }
    }
}

public struct MXSkeletonRow: View {
    private let hasLead: Bool
    private let lines: Int
    private let seed: Int

    @Environment(\.mxTheme) private var theme
    @Environment(\.mxDensity) private var density

    public init(hasLead: Bool = true, lines: Int = 2, seed: Int = 0) {
        self.hasLead = hasLead
        self.lines = min(max(lines, 1), 2)
        self.seed = seed
    }

    public var body: some View {
        let widths: [CGFloat] = [0.42, 0.55, 0.36, 0.48]
        HStack(spacing: MXSpace.leadGap) {
            if hasLead {
                Circle()
                    .fill(theme.inkFill)
                    .frame(width: density.avatarSize, height: density.avatarSize)
                    .frame(width: MXSpace.leadW)
            }
            GeometryReader { proxy in
                VStack(alignment: .leading, spacing: 9) {
                    bar(width: proxy.size.width * widths[seed % widths.count])
                    if lines > 1 {
                        bar(width: proxy.size.width * (widths[(seed + 1) % widths.count] + 0.3))
                    }
                }
                .frame(maxHeight: .infinity, alignment: .center)
            }
        }
        .padding(.horizontal, MXSpace.rowX)
        .frame(height: lines > 1 ? density.twoLineHeight : density.oneLineHeight)
        .accessibilityHidden(true)
    }

    private func bar(width: CGFloat) -> some View {
        Rectangle()
            .fill(theme.inkFill)
            .frame(width: width, height: 12)
    }
}

public struct MXSkeletonList<Content: View>: View {
    public static var showDelay: Duration { .milliseconds(150) }
    public static var minimumHold: Duration { .milliseconds(400) }

    private let isLoading: Bool
    private let rowCount: Int
    private let hasLead: Bool
    private let content: Content

    @State private var showsSkeleton = false
    @State private var holding = false
    @State private var shownAt: ContinuousClock.Instant?

    public init(isLoading: Bool, rowCount: Int = 8, hasLead: Bool = true, @ViewBuilder content: () -> Content) {
        self.isLoading = isLoading
        self.rowCount = rowCount
        self.hasLead = hasLead
        self.content = content()
    }

    public var body: some View {
        ZStack(alignment: .top) {
            if showsSkeleton || holding {
                VStack(spacing: 0) {
                    ForEach(0..<rowCount, id: \.self) { index in
                        MXSkeletonRow(hasLead: hasLead, seed: index)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .top)
                .accessibilityElement()
                .accessibilityLabel(Text("Loading"))
            } else if !isLoading {
                LazyVStack(alignment: .leading, spacing: 0) {
                    content
                }
                .frame(maxWidth: .infinity, alignment: .topLeading)
            }
        }
        .task(id: isLoading) {
            await update()
        }
    }

    private func update() async {
        let clock = ContinuousClock()
        if isLoading {
            try? await Task.sleep(for: Self.showDelay)
            guard !Task.isCancelled, isLoading else { return }
            shownAt = clock.now
            showsSkeleton = true
            return
        }
        guard showsSkeleton, let shownAt else {
            showsSkeleton = false
            return
        }
        let elapsed = shownAt.duration(to: clock.now)
        if elapsed < Self.minimumHold {
            holding = true
            showsSkeleton = false
            try? await Task.sleep(for: Self.minimumHold - elapsed)
        }
        holding = false
        showsSkeleton = false
        self.shownAt = nil
    }
}

public struct MXErrorState: View {
    private let title: String
    private let stillWorks: String?
    private let fixTitle: String?
    private let onFix: (() -> Void)?
    private let details: String?

    @Environment(\.mxTheme) private var theme
    @State private var showsDetails = false

    public init(
        title: String,
        stillWorks: String? = nil,
        fixTitle: String? = nil,
        onFix: (() -> Void)? = nil,
        details: String? = nil
    ) {
        self.title = title
        self.stillWorks = stillWorks
        self.fixTitle = fixTitle
        self.onFix = onFix
        self.details = details
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text(title)
                    .mxFont(.title)
                    .foregroundStyle(theme.text1)
                if let stillWorks {
                    Text(stillWorks)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                }
            }
            .accessibilityElement(children: .combine)
            if let fixTitle, let onFix {
                MXSecondaryButton(fixTitle, action: onFix)
            }
            if let details {
                Button {
                    withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) { showsDetails.toggle() }
                } label: {
                    HStack(spacing: MXSpace.xxs) {
                        Text("Details")
                        MXIcon(showsDetails ? .chevronDown : .chevronRight, size: .meta)
                            .accessibilityHidden(true)
                    }
                    .mxFont(.meta)
                }
                .buttonStyle(MXQuietButtonStyle(tone: .faint))
                .padding(.leading, -MXSpace.s)
                .accessibilityValue(Text(showsDetails ? "Shown" : "Hidden"))
                if showsDetails {
                    Text(details)
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text3)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                        .transition(.opacity)
                }
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.xl)
        .frame(maxWidth: .infinity, alignment: .topLeading)
    }
}
