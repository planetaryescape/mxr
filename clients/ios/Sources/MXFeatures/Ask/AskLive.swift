import SwiftUI

struct AskLiveAnswer: View {
    @Environment(\.mxTheme) private var theme
    let text: String

    var body: some View {
        Text(MxrAskText.markdown(text))
            .mxFont(.reading)
            .foregroundStyle(theme.text1)
            .tint(theme.signal)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, MXSpace.pageX)
            .accessibilityAddTraits(.updatesFrequently)
            .accessibilityIdentifier("ask.writing")
    }
}

struct AskElapsed: View {
    @Environment(\.mxTheme) private var theme
    let startedAt: Date?
    let phraseSince: Date
    let serviceName: String?

    static let slowSeconds = 20

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            let stepSeconds = max(0, Int(context.date.timeIntervalSince(phraseSince)))
            HStack(spacing: MXSpace.xs) {
                if let serviceName, stepSeconds >= Self.slowSeconds {
                    Text("\(serviceName) is slow on this, \(stepSeconds)s")
                        .mxFont(.meta)
                        .foregroundStyle(theme.cue)
                        .lineLimit(1)
                }
                if let startedAt {
                    Text("\(max(0, Int(context.date.timeIntervalSince(startedAt))))s")
                        .mxFont(.meta)
                        .monospacedDigit()
                        .foregroundStyle(theme.text3)
                }
            }
        }
        .accessibilityHidden(true)
    }
}

struct AskServiceButton: View {
    @Environment(\.mxTheme) private var theme
    let availability: MxrAskAvailability?
    let models: MxrAskModels?
    let isChanging: Bool
    let onTap: () -> Void

    private var name: String? {
        models?.currentChoice?.label ?? availability?.model ?? models?.current
    }

    private var isCloud: Bool? {
        if let choice = models?.currentChoice { return choice.cloud }
        return availability?.model == nil ? nil : availability?.leaves_machine
    }

    private var line: String {
        guard let name else { return "Choose who answers" }
        guard let isCloud else { return name }
        return "\(name) · \(isCloud ? "cloud" : "on your computer")"
    }

    var body: some View {
        if models != nil || name != nil {
            Button(action: onTap) {
                HStack(spacing: MXSpace.xxs) {
                    if isChanging {
                        ProgressView().controlSize(.mini)
                    }
                    Text(line)
                        .mxFont(.meta)
                        .lineLimit(1)
                    if models != nil {
                        MXIcon(.chevronDown, size: .meta)
                            .accessibilityHidden(true)
                    }
                }
                .foregroundStyle(theme.text3)
                .frame(minHeight: 28)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(models == nil || isChanging)
            .accessibilityLabel(name.map { "Answered by \($0). Change it" } ?? "Choose who answers")
            .accessibilityIdentifier("ask.service")
        }
    }
}

struct AskServicePicker: View {
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    let models: MxrAskModels
    let onPick: (MxrAskModelChoice) -> Void
    @State private var permission: MxrPermissionRequired?

    init(models: MxrAskModels, permission: MxrPermissionRequired? = nil, onPick: @escaping (MxrAskModelChoice) -> Void) {
        self.models = models
        self.onPick = onPick
        _permission = State(initialValue: permission)
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text("Every conversation uses this from its next message. A cloud service gets your messages and the mail Ask reads.")
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.top, MXSpace.s)
                        .padding(.bottom, MXSpace.m)
                    if let permission {
                        PermissionNeededView(permission: permission) {
                            self.permission = nil
                        }
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.bottom, MXSpace.l)
                        .accessibilityIdentifier("ask.service.permission")
                    }
                    if models.choices.isEmpty {
                        MXEmptyState(
                            title: "Nothing to choose from yet.",
                            next: "Add one in Settings on the computer that runs mxr."
                        )
                    }
                    ForEach(models.choices) { choice in
                        row(choice)
                        MXHairline()
                    }
                }
                .padding(.bottom, MXSpace.xl)
            }
            .background(theme.inkOverlay.ignoresSafeArea())
            .navigationTitle("Who answers")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                        .accessibilityIdentifier("ask.service.done")
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationBackground(theme.inkOverlay)
        .presentationDragIndicator(.visible)
    }

    private func row(_ choice: MxrAskModelChoice) -> some View {
        let isCurrent = choice.id == models.current
        return Button {
            guard choice.available, !isCurrent, permission == nil else { return }
            onPick(choice)
        } label: {
            HStack(alignment: .top, spacing: MXSpace.m) {
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    Text(choice.label)
                        .mxFont(.body)
                        .foregroundStyle(choice.available ? theme.text1 : theme.text3)
                    Text(choice.whereLine)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                    if let reason = choice.unavailable_reason, !reason.isEmpty {
                        Text(reason)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text3)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                Spacer(minLength: MXSpace.s)
                if isCurrent {
                    MXIcon(.check, size: .row)
                        .foregroundStyle(theme.signal)
                        .accessibilityLabel("In use")
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.m)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .disabled(!choice.available || permission != nil)
        .accessibilityIdentifier("ask.service.\(choice.id)")
    }
}

struct AskReadoutRowsView: View {
    private enum Rest: Equatable {
        case closed
        case loading
        case open
        case failed
    }

    @Environment(\.mxTheme) private var theme
    let rows: [MxrAskReadoutRow]
    let total: UInt64?
    let loadRest: (() async throws -> MxrAskStepRows)?
    let onOpen: (MxrAskLinkTarget) -> Void

    @State private var rest: Rest = .closed
    @State private var all: MxrAskStepRows?

    private var more: Int {
        guard let total else { return 0 }
        return max(0, Int(total) - rows.count)
    }

    var body: some View {
        if !rows.isEmpty {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                AskRowsCard(rows: rest == .open ? (all?.rows ?? rows) : rows, onOpen: onOpen)
                    .padding(.horizontal, -MXSpace.pageX)
                if more > 0, loadRest != nil {
                    Button {
                        Task { await toggle() }
                    } label: {
                        HStack(spacing: MXSpace.xs) {
                            if rest == .loading { ProgressView().controlSize(.mini) }
                            Text(buttonTitle)
                                .mxFont(.meta)
                        }
                        .foregroundStyle(theme.text2)
                        .frame(minHeight: MXHit.min)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(rest == .loading)
                    .accessibilityValue(rest == .open ? "Shown" : "Hidden")
                    .accessibilityIdentifier("ask.rows.more")
                    if rest == .failed {
                        Text("Could not load the rest.")
                            .mxFont(.meta)
                            .foregroundStyle(theme.danger)
                    }
                } else if more > 0 {
                    Text("and \(more) more")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                }
                if rest == .open, let all, all.unloaded > 0 {
                    Text("and \(all.unloaded) more matched that this step did not load")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private var buttonTitle: String {
        switch rest {
        case .loading: "Loading the rest"
        case .open: "Show fewer"
        case .closed, .failed: "and \(more) more"
        }
    }

    private func toggle() async {
        switch rest {
        case .loading:
            return
        case .open:
            rest = .closed
            return
        case .closed, .failed:
            if all != nil {
                rest = .open
                return
            }
        }
        guard let loadRest else { return }
        rest = .loading
        do {
            all = try await loadRest()
            rest = .open
        } catch is CancellationError {
            rest = .closed
        } catch {
            rest = .failed
        }
    }
}

struct AskLinkPreviewCard: View {
    private enum Load {
        case loading
        case thread(MxrThreadPreview?)
        case person(MxrPersonPageData)
        case failed
    }

    @Environment(\.mxTheme) private var theme
    let target: MxrAskLinkTarget
    let title: String
    let api: MxrAPIClient
    let accountID: String?

    @State private var load: Load = .loading

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            switch target {
            case .thread:
                threadCard
            case .person:
                personCard
            }
        }
        .padding(MXSpace.l)
        .frame(width: 320, alignment: .leading)
        .background(theme.inkOverlay)
        .task { await fetch() }
    }

    @ViewBuilder
    private var threadCard: some View {
        let preview: MxrThreadPreview? = if case .thread(let value) = load { value } else { nil }
        Text(preview?.subject.isEmpty == false ? preview?.subject ?? title : title)
            .mxFont(.bodyStrong)
            .foregroundStyle(theme.text1)
            .lineLimit(2)
        if let preview {
            Text(preview.senderLine)
                .mxFont(.meta)
                .foregroundStyle(theme.text1)
                .lineLimit(1)
            Text("\(MXDate.received(preview.latestDate)) · \(preview.message_count == 1 ? "1 message" : "\(preview.message_count) messages")")
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
            if !preview.snippet.isEmpty {
                Text(preview.snippet)
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
                    .lineLimit(3)
            }
            if preview.has_attachments || preview.unread_count > 0 {
                HStack(spacing: MXSpace.m) {
                    if preview.has_attachments {
                        Label("Attachment", systemImage: MXGlyph.attachment.systemName)
                    }
                    if preview.unread_count > 0 {
                        Label("\(preview.unread_count) unread", systemImage: MXGlyph.unread.systemName)
                    }
                }
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
            }
        }
        footer
    }

    @ViewBuilder
    private var personCard: some View {
        let page: MxrPersonPageData? = if case .person(let value) = load { value } else { nil }
        let name = page?.row.title ?? title
        HStack(alignment: .top, spacing: MXSpace.m) {
            MXAvatar(name: name, size: 40)
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                Text(name)
                    .mxFont(.bodyStrong)
                    .foregroundStyle(theme.text1)
                    .lineLimit(1)
                if let page {
                    if !page.header_line.isEmpty {
                        Text(page.header_line)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                    }
                    if !page.relationship_line.isEmpty {
                        Text(page.relationship_line)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if page.row.your_turn {
                        Text("Your turn")
                            .mxFont(.meta, weight: 600)
                            .foregroundStyle(theme.signal)
                    }
                }
            }
        }
        footer
    }

    @ViewBuilder
    private var footer: some View {
        switch load {
        case .loading:
            ProgressView().controlSize(.small)
        case .failed:
            Text("Could not load the preview.")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
        case .thread(nil):
            Text("This email is no longer in your mail.")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
        default:
            EmptyView()
        }
    }

    private func fetch() async {
        do {
            switch target {
            case .thread(let id):
                load = .thread(try await api.fetchThreadPreview(threadID: id))
            case .person(let id):
                load = .person(try await api.fetchPersonPreview(person: id, accountID: accountID))
            }
        } catch is CancellationError {
            return
        } catch {
            load = .failed
        }
    }
}

struct AskLinkPreviewModifier: ViewModifier {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    let target: MxrAskLinkTarget?
    let title: String
    let onOpen: (MxrAskLinkTarget) -> Void

    func body(content: Content) -> some View {
        if let target {
            content.contextMenu {
                Button {
                    onOpen(target)
                } label: {
                    switch target {
                    case .thread: Label("Open email", systemImage: MXGlyph.read.systemName)
                    case .person: Label("Open person", systemImage: MXGlyph.sender.systemName)
                    }
                }
            } preview: {
                AskLinkPreviewCard(target: target, title: title, api: store.api, accountID: store.selectedAccountID)
                    .environment(\.mxTheme, theme)
            }
        } else {
            content
        }
    }
}

extension View {
    func askLinkPreview(_ target: MxrAskLinkTarget?, title: String, onOpen: @escaping (MxrAskLinkTarget) -> Void) -> some View {
        modifier(AskLinkPreviewModifier(target: target, title: title, onOpen: onOpen))
    }
}

struct AskCitedLinks: View {
    @Environment(\.mxTheme) private var theme
    let citations: [MxrAskCitation]
    let onOpen: (MxrAskLinkTarget) -> Void

    var body: some View {
        if !citations.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: MXSpace.s) {
                    ForEach(citations) { citation in
                        Button {
                            onOpen(citation.target)
                        } label: {
                            HStack(spacing: MXSpace.xs) {
                                MXIcon(glyph(citation.target), size: .meta)
                                    .accessibilityHidden(true)
                                Text(citation.title)
                                    .mxFont(.meta)
                                    .lineLimit(1)
                            }
                            .foregroundStyle(theme.text1)
                            .padding(.horizontal, MXSpace.m)
                            .frame(maxWidth: 240, minHeight: 36)
                            .background(Capsule(style: .continuous).fill(theme.inkLamp))
                            .contentShape(Capsule(style: .continuous))
                        }
                        .buttonStyle(.plain)
                        .askLinkPreview(citation.target, title: citation.title, onOpen: onOpen)
                        .accessibilityHint("Touch and hold to preview")
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Cited in this reply")
            .accessibilityIdentifier("ask.cited")
        }
    }

    private func glyph(_ target: MxrAskLinkTarget) -> MXGlyph {
        switch target {
        case .thread: .read
        case .person: .sender
        }
    }
}
