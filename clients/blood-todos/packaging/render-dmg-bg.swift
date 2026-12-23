import AppKit
import CoreGraphics
import Foundation

func renderBackground(width: Int, height: Int, scale: CGFloat, outputPath: String) throws {
    let pixelW = Int(CGFloat(width) * scale)
    let pixelH = Int(CGFloat(height) * scale)
    guard let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: pixelW,
        pixelsHigh: pixelH,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    ) else {
        throw NSError(domain: "DmgBg", code: 1)
    }
    rep.size = NSSize(width: width, height: height)

    NSGraphicsContext.saveGraphicsState()
    guard let nsCtx = NSGraphicsContext(bitmapImageRep: rep) else {
        throw NSError(domain: "DmgBg", code: 2)
    }
    NSGraphicsContext.current = nsCtx
    let ctx = nsCtx.cgContext
    let w = CGFloat(width)
    let h = CGFloat(height)
    let cs = CGColorSpaceCreateDeviceRGB()

    let bgColors = [
        CGColor(colorSpace: cs, components: [0.965, 0.971, 0.984, 1.0])!,
        CGColor(colorSpace: cs, components: [0.918, 0.931, 0.955, 1.0])!,
    ] as CFArray
    if let grad = CGGradient(colorsSpace: cs, colors: bgColors, locations: [0.0, 1.0]) {
        ctx.drawLinearGradient(
            grad,
            start: CGPoint(x: w * 0.5, y: h),
            end: CGPoint(x: w * 0.5, y: 0),
            options: []
        )
    }

    let glowColors = [
        CGColor(colorSpace: cs, components: [0.365, 0.663, 1.0, 0.12])!,
        CGColor(colorSpace: cs, components: [0.239, 0.820, 0.604, 0.06])!,
        CGColor(colorSpace: cs, components: [0.239, 0.820, 0.604, 0.0])!,
    ] as CFArray
    if let radial = CGGradient(colorsSpace: cs, colors: glowColors, locations: [0.0, 0.55, 1.0]) {
        ctx.drawRadialGradient(
            radial,
            startCenter: CGPoint(x: w * 0.5, y: h * 0.50),
            startRadius: 0,
            endCenter: CGPoint(x: w * 0.5, y: h * 0.50),
            endRadius: 270,
            options: [.drawsBeforeStartLocation]
        )
    }

    ctx.setFillColor(CGColor(colorSpace: cs, components: [0.09, 0.12, 0.18, 0.045])!)
    let spacing: CGFloat = 22
    var gx: CGFloat = 22
    while gx < w - 16 {
        var gy: CGFloat = 22
        while gy < h - 16 {
            ctx.fillEllipse(in: CGRect(x: gx - 0.8, y: gy - 0.8, width: 1.6, height: 1.6))
            gy += spacing
        }
        gx += spacing
    }

    let slotY: CGFloat = h - 210
    let leftCenter = CGPoint(x: 178, y: slotY)
    let rightCenter = CGPoint(x: 482, y: slotY)
    let plateW: CGFloat = 166
    let plateH: CGFloat = 178
    let plateRadius: CGFloat = 28

    func drawPlate(center: CGPoint, dashed: Bool) {
        let rect = CGRect(
            x: center.x - plateW * 0.5,
            y: center.y - plateH * 0.5,
            width: plateW,
            height: plateH
        )
        let path = CGPath(roundedRect: rect, cornerWidth: plateRadius, cornerHeight: plateRadius, transform: nil)
        ctx.saveGState()
        if !dashed {
            ctx.setShadow(
                offset: CGSize(width: 0, height: -4),
                blur: 18,
                color: CGColor(colorSpace: cs, components: [0.06, 0.09, 0.16, 0.08])!
            )
        }
        ctx.addPath(path)
        ctx.setFillColor(
            CGColor(
                colorSpace: cs,
                components: dashed ? [1.0, 1.0, 1.0, 0.42] : [1.0, 1.0, 1.0, 0.78]
            )!
        )
        ctx.fillPath()
        ctx.restoreGState()

        ctx.saveGState()
        ctx.addPath(path)
        if dashed {
            ctx.setLineDash(phase: 0, lengths: [6, 5])
            ctx.setStrokeColor(CGColor(colorSpace: cs, components: [0.24, 0.46, 0.72, 0.38])!)
            ctx.setLineWidth(1.5)
        } else {
            ctx.setStrokeColor(CGColor(colorSpace: cs, components: [0.08, 0.12, 0.20, 0.10])!)
            ctx.setLineWidth(1.0)
        }
        ctx.strokePath()
        ctx.restoreGState()
    }

    drawPlate(center: leftCenter, dashed: false)
    drawPlate(center: rightCenter, dashed: true)

    let arrowStartX: CGFloat = 286
    let arrowEndX: CGFloat = 374
    let arrowY: CGFloat = slotY

    let arrowPath = CGMutablePath()
    arrowPath.move(to: CGPoint(x: arrowStartX, y: arrowY))
    arrowPath.addLine(to: CGPoint(x: arrowEndX - 4, y: arrowY))
    arrowPath.move(to: CGPoint(x: arrowEndX - 18, y: arrowY + 13))
    arrowPath.addLine(to: CGPoint(x: arrowEndX, y: arrowY))
    arrowPath.addLine(to: CGPoint(x: arrowEndX - 18, y: arrowY - 13))

    ctx.saveGState()
    ctx.setLineWidth(4.0)
    ctx.setLineCap(.round)
    ctx.setLineJoin(.round)
    ctx.addPath(arrowPath)
    ctx.replacePathWithStrokedPath()
    ctx.clip()
    let arrowColors = [
        CGColor(colorSpace: cs, components: [0.220, 0.510, 0.945, 1.0])!,
        CGColor(colorSpace: cs, components: [0.145, 0.725, 0.525, 1.0])!,
    ] as CFArray
    if let arrowGrad = CGGradient(colorsSpace: cs, colors: arrowColors, locations: [0.0, 1.0]) {
        ctx.drawLinearGradient(
            arrowGrad,
            start: CGPoint(x: arrowStartX, y: arrowY),
            end: CGPoint(x: arrowEndX, y: arrowY),
            options: []
        )
    }
    ctx.restoreGState()

    let titleStyle = NSMutableParagraphStyle()
    titleStyle.alignment = .center
    let titleAttrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: 22, weight: .semibold),
        .foregroundColor: NSColor(calibratedRed: 0.09, green: 0.11, blue: 0.16, alpha: 1.0),
        .paragraphStyle: titleStyle,
    ]
    NSAttributedString(string: "Email To-Dos", attributes: titleAttrs)
        .draw(in: NSRect(x: 0, y: h - 58, width: w, height: 30))

    let subAttrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: 13, weight: .regular),
        .foregroundColor: NSColor(calibratedRed: 0.34, green: 0.39, blue: 0.47, alpha: 1.0),
        .paragraphStyle: titleStyle,
    ]
    NSAttributedString(string: "Drag into Applications to install", attributes: subAttrs)
        .draw(in: NSRect(x: 0, y: h - 82, width: w, height: 22))

    let footAttrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: 11, weight: .medium),
        .foregroundColor: NSColor(calibratedRed: 0.43, green: 0.48, blue: 0.56, alpha: 0.9),
        .paragraphStyle: titleStyle,
    ]
    NSAttributedString(string: "Built with Blood on mxr  ·  mxr.sh", attributes: footAttrs)
        .draw(in: NSRect(x: 0, y: 20, width: w, height: 18))

    NSGraphicsContext.restoreGraphicsState()

    guard let pngData = rep.representation(using: .png, properties: [:]) else {
        throw NSError(domain: "DmgBg", code: 3)
    }
    try pngData.write(to: URL(fileURLWithPath: outputPath))
}

let args = CommandLine.arguments
guard args.count >= 3 else {
    fputs("Usage: render-dmg-bg.swift <out-1x.png> <out-2x.png>\n", stderr)
    exit(2)
}

try renderBackground(width: 660, height: 400, scale: 1.0, outputPath: args[1])
try renderBackground(width: 660, height: 400, scale: 2.0, outputPath: args[2])
