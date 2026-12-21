import SwiftUI

struct MXMailMark: View {
    @Environment(\.mxTheme) private var theme
    var size: CGFloat = MXSize.mailMark

    var body: some View {
        Canvas { context, canvasSize in
            let s = min(canvasSize.width, canvasSize.height) / 32
            let packetRect = CGRect(x: 2.5 * s, y: 5 * s, width: 27 * s, height: 22 * s)
            let packetPath = Path(roundedRect: packetRect, cornerRadius: 4.4 * s)

            context.fill(packetPath, with: .color(theme.inkLamp))

            var flap = Path()
            flap.move(to: CGPoint(x: 2.5 * s, y: 6.2 * s))
            flap.addLine(to: CGPoint(x: 16 * s, y: 15.6 * s))
            flap.addLine(to: CGPoint(x: 29.5 * s, y: 6.2 * s))
            context.drawLayer { layer in
                layer.clip(to: packetPath)
                layer.stroke(
                    flap,
                    with: .color(theme.ruleStrong),
                    style: StrokeStyle(lineWidth: 1.7 * s, lineCap: .round, lineJoin: .round)
                )
            }

            context.stroke(
                packetPath,
                with: .color(theme.ruleStrong),
                style: StrokeStyle(lineWidth: 1.6 * s)
            )

            var prompt = Path()
            prompt.move(to: CGPoint(x: 7.8 * s, y: 13.1 * s))
            prompt.addLine(to: CGPoint(x: 13.5 * s, y: 17.3 * s))
            prompt.addLine(to: CGPoint(x: 7.8 * s, y: 21.5 * s))
            context.stroke(
                prompt,
                with: .color(theme.signal),
                style: StrokeStyle(lineWidth: 3.1 * s, lineCap: .round, lineJoin: .round)
            )

            let cursorRect = CGRect(x: 16 * s, y: 19 * s, width: 8.4 * s, height: 2.9 * s)
            context.fill(
                Path(roundedRect: cursorRect, cornerRadius: 1.45 * s),
                with: .color(theme.text1)
            )

            let dotR = 1.5 * s
            let dotRect = CGRect(
                x: 16 * s - dotR,
                y: 15.6 * s - dotR,
                width: dotR * 2,
                height: dotR * 2
            )
            context.fill(Path(ellipseIn: dotRect), with: .color(theme.cue))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
