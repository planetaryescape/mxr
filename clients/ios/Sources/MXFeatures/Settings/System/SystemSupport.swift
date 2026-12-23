import SwiftUI

struct SystemIntro: View {
    @Environment(\.mxTheme) private var theme
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text)
            .mxFont(.body)
            .foregroundStyle(theme.text2)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.s)
            .padding(.bottom, MXSpace.m)
    }
}

struct SystemFactRow: View {
    @Environment(\.mxTheme) private var theme
    let label: String
    let value: String
    let tone: MXTone

    init(_ label: String, _ value: String, tone: MXTone = .primary) {
        self.label = label
        self.value = value
        self.tone = tone
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: MXSpace.m) {
            Text(label)
                .mxFont(.body)
                .foregroundStyle(theme.text2)
            Spacer(minLength: MXSpace.s)
            Text(value)
                .mxFont(.body)
                .foregroundStyle(tone.color(in: theme))
                .multilineTextAlignment(.trailing)
                .textSelection(.enabled)
        }
        .padding(.horizontal, MXSpace.pageX)
        .frame(minHeight: MXHit.min)
        .accessibilityElement(children: .combine)
    }
}

struct SystemSampleNotice: View {
    var body: some View {
        MXEmptyState(
            title: "Connect your server to see this.",
            next: "Sample mail has no server behind it."
        )
    }
}

enum SystemText {
    static func bytes(_ count: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: count), countStyle: .file)
    }

    static func errorMessage(_ error: Error) -> String {
        (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
    }
}
