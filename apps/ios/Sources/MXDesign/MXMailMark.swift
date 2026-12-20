import SwiftUI

struct MXMailMark: View {
    @Environment(\.mxTheme) private var theme
    var size: CGFloat = MXSize.mailMark

    var body: some View {
        ZStack {
            Rectangle()
                .strokeBorder(theme.signal, lineWidth: size / 14)
                .frame(width: size * 0.7, height: size * 0.7)
                .rotationEffect(.degrees(45))
            Capsule()
                .fill(theme.text1)
                .frame(width: size * 0.52, height: size / 16)
            Circle()
                .fill(theme.cue)
                .frame(width: size / 6)
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
