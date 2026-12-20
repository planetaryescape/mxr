import SwiftUI

public enum MXSpace {
    public static let unit: CGFloat = 4
    public static let xxs: CGFloat = 2
    public static let xs: CGFloat = 4
    public static let s: CGFloat = 8
    public static let m: CGFloat = 12
    public static let l: CGFloat = 16
    public static let xl: CGFloat = 24
    public static let xxl: CGFloat = 32

    public static let pageX: CGFloat = 16
    public static let pageXWide: CGFloat = 20
    public static let wideScreenWidth: CGFloat = 430
    public static let rowX: CGFloat = 16
    public static let leadW: CGFloat = 40
    public static let leadWAmount: CGFloat = 88
    public static let leadGap: CGFloat = 12
    public static let section: CGFloat = 24
    public static let eyebrowBelow: CGFloat = 6
    public static let readerTop: CGFloat = 20
    public static let thumbFraction: CGFloat = 0.4
    public static let toastGap: CGFloat = 8

    public static func pageX(forWidth width: CGFloat) -> CGFloat {
        width >= wideScreenWidth ? pageXWide : pageX
    }
}

public enum MXRadius {
    public static let none: CGFloat = 0
    public static let control: CGFloat = 10
    public static let card: CGFloat = 18
}

public enum MXHit {
    public static let min: CGFloat = 44
    public static let gap: CGFloat = 8
}

public enum MXSize {
    public static let checkbox: CGFloat = 22
    public static let accountMarkHeight: CGFloat = 18
    public static let liveDot: CGFloat = 7
    public static let labelSquare: CGFloat = 6
    public static let toastHeight: CGFloat = 48
    public static let landingLine: CGFloat = 2
    public static let progressLine: CGFloat = 2
    public static let segmentHeight: CGFloat = 36
    public static let chipHeight: CGFloat = 32
    public static let lowTide: CGFloat = 112
    public static let lowTideSmall: CGFloat = 56
    public static let mailMark: CGFloat = 52
    public static let modeTile: CGFloat = 36
    public static let countHeight: CGFloat = 24
}

public enum MXMotion {
    public static let fast: TimeInterval = 0.12
    public static let base: TimeInterval = 0.18
    public static let slow: TimeInterval = 0.28
    public static let land: TimeInterval = 0.60
    public static let pulse: TimeInterval = 1.5
    public static let scene: TimeInterval = 1.8

    public static let autoAdvanceShift: CGFloat = 24
    public static let riseDistance: CGFloat = 8

    public static func easeOut(duration: TimeInterval) -> Animation {
        .timingCurve(0.23, 1, 0.32, 1, duration: duration)
    }

    public static func easeIn(duration: TimeInterval) -> Animation {
        .timingCurve(0.4, 0, 1, 1, duration: duration)
    }

    public static func spring(duration: TimeInterval) -> Animation {
        .spring(duration: duration, bounce: 0)
    }

    public static var fade: Animation {
        .easeInOut(duration: fast)
    }

    public static func easeOutProgress(_ time: Double) -> Double {
        MXCubicBezier.easeOut.value(at: time)
    }
}

struct MXCubicBezier: Sendable {
    let x1: Double
    let y1: Double
    let x2: Double
    let y2: Double

    static let easeOut = MXCubicBezier(x1: 0.23, y1: 1, x2: 0.32, y2: 1)
    static let easeIn = MXCubicBezier(x1: 0.4, y1: 0, x2: 1, y2: 1)

    func value(at time: Double) -> Double {
        let x = min(max(time, 0), 1)
        if x == 0 || x == 1 { return x }
        var lower = 0.0
        var upper = 1.0
        var t = x
        for _ in 0..<32 {
            let current = sample(t, x1, x2)
            if abs(current - x) < 1e-6 { break }
            if current < x { lower = t } else { upper = t }
            t = (lower + upper) / 2
        }
        return sample(t, y1, y2)
    }

    private func sample(_ t: Double, _ p1: Double, _ p2: Double) -> Double {
        let inverse = 1 - t
        return 3 * inverse * inverse * t * p1 + 3 * inverse * t * t * p2 + t * t * t
    }
}
