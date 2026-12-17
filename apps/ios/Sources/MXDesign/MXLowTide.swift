import SwiftUI

public enum MXLowTideSize: Sendable {
    case full
    case small

    public var height: CGFloat {
        switch self {
        case .full: MXSize.lowTide
        case .small: MXSize.lowTideSmall
        }
    }
}

public enum MXLowTideMemory {
    static let workValue = "work"
    static let clearValue = "clear"

    static func stateKey(_ place: String) -> String { "mx.lowTide.\(place)" }
    static func dayKey(_ place: String) -> String { "mx.lowTide.day.\(place)" }

    public static func localDay(_ date: Date = .now, calendar: Calendar = .current) -> String {
        let parts = calendar.dateComponents([.year, .month, .day], from: date)
        let year = parts.year ?? 0
        let month = parts.month ?? 0
        let day = parts.day ?? 0
        return "\(year)-\(month < 10 ? "0" : "")\(month)-\(day < 10 ? "0" : "")\(day)"
    }

    public static func noteWork(_ place: String, defaults: UserDefaults = .standard) {
        if defaults.string(forKey: stateKey(place)) != workValue {
            defaults.set(workValue, forKey: stateKey(place))
        }
    }

    public static func claim(
        _ place: String,
        now: Date = .now,
        calendar: Calendar = .current,
        defaults: UserDefaults = .standard
    ) -> Bool {
        let earned = defaults.string(forKey: stateKey(place)) == workValue
        defaults.set(clearValue, forKey: stateKey(place))
        guard earned else { return false }
        let today = localDay(now, calendar: calendar)
        if defaults.string(forKey: dayKey(place)) == today { return false }
        defaults.set(today, forKey: dayKey(place))
        return true
    }
}

struct MXLowTidePalette: Sendable {
    let sand: Color
    let pool: Color
    let wet: Color
    let water: Color
    let deep: Color
    let edge: Color
    let signal: Color
    let cue: Color

    init(theme: MXTheme) {
        sand = theme.inkDesk
        pool = theme.tint(theme.signal, percent: 0.16)
        wet = theme.tint(theme.signal, percent: 0.09)
        water = theme.tint(theme.signal, percent: 0.14)
        deep = theme.tint(theme.signal, percent: 0.22)
        edge = theme.tint(theme.signal, percent: 0.55)
        signal = theme.signal
        cue = theme.cue
    }
}

struct MXSmoothQuadPath {
    private(set) var path = Path()
    private var current = CGPoint.zero
    private var lastControl: CGPoint?

    mutating func move(_ x: CGFloat, _ y: CGFloat) {
        current = CGPoint(x: x, y: y)
        lastControl = nil
        path.move(to: current)
    }

    mutating func line(_ x: CGFloat, _ y: CGFloat) {
        current = CGPoint(x: x, y: y)
        lastControl = nil
        path.addLine(to: current)
    }

    mutating func horizontal(_ x: CGFloat) {
        line(x, current.y)
    }

    mutating func vertical(_ y: CGFloat) {
        line(current.x, y)
    }

    mutating func quad(_ cx: CGFloat, _ cy: CGFloat, _ x: CGFloat, _ y: CGFloat) {
        let control = CGPoint(x: cx, y: cy)
        current = CGPoint(x: x, y: y)
        lastControl = control
        path.addQuadCurve(to: current, control: control)
    }

    mutating func smooth(_ x: CGFloat, _ y: CGFloat) {
        let control = lastControl.map { CGPoint(x: 2 * current.x - $0.x, y: 2 * current.y - $0.y) } ?? current
        quad(control.x, control.y, x, y)
    }

    mutating func close() {
        path.closeSubpath()
        lastControl = nil
    }
}

enum MXLowTideShapes {
    static let width: CGFloat = 480
    static let height: CGFloat = 120

    static let wetSand: Path = {
        var p = MXSmoothQuadPath()
        p.move(0, 58)
        p.quad(60, 52, 120, 57)
        p.smooth(240, 55)
        p.smooth(360, 58)
        p.smooth(480, 54)
        p.vertical(76)
        p.quad(400, 72, 320, 75)
        p.smooth(160, 74)
        p.smooth(0, 77)
        p.close()
        return p.path
    }()

    static let sea: Path = {
        var p = MXSmoothQuadPath()
        p.move(0, 0)
        p.horizontal(480)
        p.vertical(54)
        p.quad(420, 58, 360, 55)
        p.smooth(240, 52)
        p.smooth(120, 56)
        p.smooth(0, 52)
        p.close()
        return p.path
    }()

    static let deepSea: Path = {
        var p = MXSmoothQuadPath()
        p.move(0, 0)
        p.horizontal(480)
        p.vertical(34)
        p.quad(400, 38, 320, 35)
        p.smooth(160, 33)
        p.smooth(0, 36)
        p.close()
        return p.path
    }()

    static let waterline: Path = {
        var p = MXSmoothQuadPath()
        p.move(0, 52)
        p.quad(60, 56, 120, 56)
        p.smooth(240, 52)
        p.smooth(360, 55)
        p.smooth(480, 54)
        return p.path
    }()

    static let pools: Path = {
        var p = Path()
        p.addEllipse(in: CGRect(x: 108 - 34, y: 92 - 5, width: 68, height: 10))
        p.addEllipse(in: CGRect(x: 296 - 46, y: 102 - 6, width: 92, height: 12))
        p.addEllipse(in: CGRect(x: 408 - 22, y: 86 - 3.5, width: 44, height: 7))
        return p
    }()

    static let signalGlints: Path = {
        var p = Path()
        for (x, y, r) in [(96.0, 91.0, 1.6), (286.0, 103.0, 1.2), (414.0, 86.0, 1.3)] {
            p.addEllipse(in: CGRect(x: x - r, y: y - r, width: r * 2, height: r * 2))
        }
        return p
    }()

    static let cueGlint = Path(ellipseIn: CGRect(x: 310 - 2, y: 101 - 2, width: 4, height: 4))
}

public struct MXLowTideScene: View, Animatable {
    public var progress: Double
    private let size: MXLowTideSize

    @Environment(\.mxTheme) private var theme

    public init(size: MXLowTideSize = .full, progress: Double = 1) {
        self.size = size
        self.progress = progress
    }

    nonisolated public var animatableData: Double {
        get { progress }
        set { progress = newValue }
    }

    public var body: some View {
        let palette = MXLowTidePalette(theme: theme)
        let time = min(max(progress, 0), 1)
        Canvas { context, canvasSize in
            MXLowTideScene.draw(in: &context, size: canvasSize, palette: palette, time: time)
        }
        .frame(height: size.height)
        .frame(maxWidth: .infinity)
        .mask {
            LinearGradient(
                stops: [
                    .init(color: palette.sand.opacity(0), location: 0),
                    .init(color: palette.sand, location: 0.18),
                    .init(color: palette.sand, location: 0.82),
                    .init(color: palette.sand.opacity(0), location: 1),
                ],
                startPoint: .leading,
                endPoint: .trailing
            )
            .mask {
                LinearGradient(
                    stops: [
                        .init(color: palette.sand.opacity(0), location: 0),
                        .init(color: palette.sand, location: 0.45),
                        .init(color: palette.sand, location: 1),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
            }
        }
        .accessibilityHidden(true)
    }

    static func draw(in context: inout GraphicsContext, size: CGSize, palette: MXLowTidePalette, time: Double) {
        let scale = max(size.width / MXLowTideShapes.width, size.height / MXLowTideShapes.height)
        let originX = (size.width - MXLowTideShapes.width * scale) / 2
        let originY = (size.height - MXLowTideShapes.height * scale) / 2
        func place(_ path: Path, dx: CGFloat = 0, dy: CGFloat = 0) -> Path {
            path.applying(
                CGAffineTransform(translationX: originX + dx * scale, y: originY + dy * scale)
                    .scaledBy(x: scale, y: scale)
            )
        }

        let eased = CGFloat(MXMotion.easeOutProgress(time))
        let glintTime = min(max((time - 0.4) / 0.6, 0), 1)
        let glintOpacity = 0.85 * MXMotion.easeOutProgress(glintTime)

        context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(palette.sand))
        context.fill(place(MXLowTideShapes.pools), with: .color(palette.pool))

        var wet = context
        wet.opacity = 1 - 0.45 * Double(eased)
        wet.fill(place(MXLowTideShapes.wetSand, dy: 16 * (1 - eased)), with: .color(palette.wet))

        let waterX = -6 * (1 - eased)
        let waterY = 18 * (1 - eased)
        context.fill(place(MXLowTideShapes.sea, dx: waterX, dy: waterY), with: .color(palette.water))
        context.fill(place(MXLowTideShapes.deepSea, dx: waterX, dy: waterY), with: .color(palette.deep))
        context.stroke(
            place(MXLowTideShapes.waterline, dx: waterX, dy: waterY),
            with: .color(palette.edge),
            lineWidth: 1
        )

        guard glintOpacity > 0 else { return }
        var glints = context
        glints.opacity = glintOpacity
        glints.fill(place(MXLowTideShapes.signalGlints), with: .color(palette.signal))
        glints.fill(place(MXLowTideShapes.cueGlint), with: .color(palette.cue))
    }
}

public struct MXLowTide: View {
    private let size: MXLowTideSize
    private let plays: Bool

    @Environment(\.mxReducesMotion) private var reduceMotion
    @State private var progress: Double
    @State private var hasPlayed = false

    public init(size: MXLowTideSize = .full, plays: Bool = true) {
        self.size = size
        self.plays = plays
        _progress = State(initialValue: plays ? 0 : 1)
    }

    public var body: some View {
        MXLowTideScene(size: size, progress: progress)
            .onAppear(perform: play)
    }

    private func play() {
        guard plays, !hasPlayed else { return }
        hasPlayed = true
        guard !reduceMotion else {
            progress = 1
            return
        }
        progress = 0
        withAnimation(.linear(duration: MXMotion.scene)) {
            progress = 1
        }
        MXHaptics.shared.lowTide()
    }
}

struct MXLowTideWorkModifier: ViewModifier {
    let place: String
    let hasWork: Bool

    func body(content: Content) -> some View {
        content
            .onAppear {
                if hasWork { MXLowTideMemory.noteWork(place) }
            }
            .onChange(of: hasWork) { _, work in
                if work { MXLowTideMemory.noteWork(place) }
            }
    }
}

extension View {
    public func mxLowTideWork(place: String, hasWork: Bool) -> some View {
        modifier(MXLowTideWorkModifier(place: place, hasWork: hasWork))
    }
}
