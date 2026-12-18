import SwiftUI

public struct NewsletterReaderView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var appTheme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.mxReducesMotion) private var reduceMotion

    private let onNavigate: (AppRoute) -> Void

    @State private var keys: [String]
    @State private var index: Int
    @State private var currentKey: String
    @State private var detail: MxrReadingItemDetail?
    @State private var loadError: String?
    @State private var isLoading = false
    @State private var showsOriginal = false
    @State private var showsTextSheet = false
    @State private var progress: Double = 0
    @State private var lastSavedProgress: Double = -1
    @State private var pendingRestore: Double?
    @State private var scrollPosition = ScrollPosition(edge: .top)
    @State private var originalHeight: CGFloat = 480
    @State private var safariItem: MailURLItem?
    @State private var moveTarget: ReaderMoveTarget?
    @State private var showsUnsubscribe = false
    @State private var isActing = false
    @State private var advanceOffset: CGFloat = 0
    @State private var advanceOpacity: Double = 1

    @AppStorage("mxr.reader.paper") private var paperOverride = false
    @AppStorage("mxr.reader.narrow") private var narrowColumn = false

    public init(itemKey: String, listKeys: [String], initialIndex: Int, onNavigate: @escaping (AppRoute) -> Void) {
        let list = listKeys.isEmpty ? [itemKey] : listKeys
        let start = list.firstIndex(of: itemKey) ?? min(max(initialIndex, 0), max(list.count - 1, 0))
        self.onNavigate = onNavigate
        self._keys = State(initialValue: list)
        self._index = State(initialValue: start)
        self._currentKey = State(initialValue: itemKey)
    }

    private var theme: MXTheme { paperOverride ? MXTheme.paper : appTheme }

    private var item: MxrReadingItem? {
        if let detail, detail.item.item_key == currentKey { return detail.item }
        return store.readingItem(forKey: currentKey)
    }

    private var currentDetail: MxrReadingItemDetail? {
        guard let detail, detail.item.item_key == currentKey else { return nil }
        return detail
    }

    private var position: Int { keys.firstIndex(of: currentKey) ?? index }

    private var nextItem: MxrReadingItem? {
        let next = position + 1
        guard keys.indices.contains(next) else { return nil }
        return store.readingItem(forKey: keys[next])
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: MXSpace.l) {
                if let item {
                    header(item)
                    if showsOriginal {
                        originalCanvas
                    } else {
                        article(item)
                    }
                    endMatter(item)
                } else if let loadError {
                    MXErrorState(
                        title: "This issue did not open.",
                        stillWorks: "Your other reading is still here.",
                        fixTitle: "Try again",
                        onFix: { Task { await load() } },
                        details: loadError
                    )
                    .padding(.horizontal, -MXSpace.pageX)
                } else {
                    ProgressView()
                        .tint(theme.text3)
                        .frame(maxWidth: .infinity, minHeight: 200)
                }
            }
            .frame(maxWidth: narrowColumn ? 560 : .infinity, alignment: .leading)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.readerTop)
            .padding(.bottom, 120)
            .modifier(MailAdvanceModifier(offset: advanceOffset, opacity: advanceOpacity))
        }
        .scrollPosition($scrollPosition)
        .onScrollGeometryChange(for: ReaderScrollMetrics.self) { geometry in
            ReaderScrollMetrics(
                offset: geometry.contentOffset.y + geometry.contentInsets.top,
                maxOffset: max(geometry.contentSize.height + geometry.contentInsets.top + geometry.contentInsets.bottom - geometry.containerSize.height, 0)
            )
        } action: { _, metrics in
            if metrics.maxOffset > 1 {
                progress = min(max(metrics.offset / metrics.maxOffset, 0), 1)
            }
            if let restore = pendingRestore, metrics.maxOffset > 200 {
                pendingRestore = nil
                scrollPosition.scrollTo(y: restore * metrics.maxOffset)
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) { progressBar }
        .environment(\.mxTheme, theme)
        .environment(\.mxReaderFontOffset, min(max(store.readerFontOffset, MXFontFactory.readerOffsetRange.lowerBound), MXFontFactory.readerOffsetRange.upperBound))
        .environment(\.openURL, OpenURLAction { url in MainActor.assumeIsolated { handle(url) } })
        .background(theme.inkLamp.ignoresSafeArea())
        .mxInlineTitle(item?.source ?? "Reading")
        .toolbar { topToolbar }
        .toolbar { bottomToolbar }
        .task(id: currentKey) {
            await load()
            await progressLoop()
        }
        .onDisappear {
            Task { await saveProgress() }
        }
        .sheet(isPresented: $showsTextSheet) {
            ReaderTextSheet(paperOverride: $paperOverride, narrowColumn: $narrowColumn)
        }
        .sheet(item: $safariItem) { link in
            SafariSheetView(url: link.url)
                .ignoresSafeArea()
        }
        .sheet(item: $moveTarget) { target in
            if let item {
                MoveToModeSheet(
                    messageID: item.message_id,
                    senderLabel: item.source.isEmpty ? item.sender_email : item.source,
                    subjectLabel: item.title,
                    initialSenderRule: target.senderRule
                ) { mode in
                    if mode != "reading" {
                        store.removeReadingItem(item.item_key)
                        Task { await advanceAfterAction() }
                    }
                }
            }
        }
        .sheet(isPresented: $showsUnsubscribe) {
            if let item {
                let issues = store.readingIssues(from: item)
                let target = store.readingUnsubscribeTarget(item)
                UnsubscribeSenderSheet(target: target, readingIssues: issues) { result in
                    Task { await unsubscribed(result, name: target.name, issues: issues) }
                }
            }
        }
    }

    private var progressBar: some View {
        ZStack(alignment: .leading) {
            Rectangle()
                .fill(theme.ruleSoft)
            Rectangle()
                .fill(theme.signal)
                .scaleEffect(x: max(progress, 0.001), y: 1, anchor: .leading)
        }
        .frame(height: MXSize.progressLine)
        .accessibilityElement()
        .accessibilityLabel("Reading progress")
        .accessibilityValue("\(Int((progress * 100).rounded())) percent")
    }

    private func header(_ item: MxrReadingItem) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            Text("\(item.source) · \(MXDate.received(item.arrived_at)) · \(max(item.minutes, 1)) min")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
            Text(item.title)
                .mxFont(.display)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
        }
    }

    @ViewBuilder
    private func article(_ item: MxrReadingItem) -> some View {
        if let detail = currentDetail {
            if detail.paragraphs.isEmpty {
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    Text("This issue has no article text.")
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                    if detail.html != nil {
                        MXQuietButton("Show the original") { showsOriginal = true }
                            .padding(.leading, -MXSpace.s)
                    } else {
                        MXQuietButton("Open the email") {
                            onNavigate(.thread(threadID: item.thread_id))
                        }
                        .padding(.leading, -MXSpace.s)
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: MXSpace.l) {
                    ForEach(Array(detail.paragraphs.enumerated()), id: \.offset) { _, paragraph in
                        paragraphView(paragraph)
                    }
                }
                .textSelection(.enabled)
            }
        } else if isLoading {
            VStack(alignment: .leading, spacing: MXSpace.m) {
                if let standfirst = item.standfirst, !standfirst.isEmpty {
                    Text(standfirst)
                        .mxFont(.reading)
                        .foregroundStyle(theme.text2)
                }
                ProgressView()
                    .tint(theme.text3)
            }
        } else if let loadError {
            MXErrorState(
                title: "The article did not load.",
                stillWorks: "The original email is still in your mail.",
                fixTitle: "Try again",
                onFix: { Task { await load() } },
                details: loadError
            )
            .padding(.horizontal, -MXSpace.pageX)
        }
    }

    @ViewBuilder
    private func paragraphView(_ paragraph: MxrReadingParagraph) -> some View {
        let text = MailText.inlineMarkdown(paragraph.text, linkColor: theme.signal)
        switch paragraph.kind {
        case "heading":
            Text(text)
                .mxFont(.heading)
                .foregroundStyle(theme.text1)
                .padding(.top, MXSpace.s)
                .accessibilityAddTraits(.isHeader)
        case "quote":
            HStack(alignment: .top, spacing: MXSpace.m) {
                Rectangle()
                    .fill(theme.signal)
                    .frame(width: 2)
                Text(text)
                    .mxFont(.reading)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .fixedSize(horizontal: false, vertical: true)
        case "list_item":
            HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                Text("•")
                    .mxFont(.reading)
                    .foregroundStyle(theme.text3)
                    .accessibilityHidden(true)
                Text(text)
                    .mxFont(.reading)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
            }
        default:
            Text(text)
                .mxFont(.reading)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder
    private var originalCanvas: some View {
        if let html = currentDetail?.html, !html.isEmpty, let item {
            EmailHTMLWebView(
                messageID: item.message_id,
                html: html,
                canvasMode: appTheme.isDark ? .lightPage : .original,
                isDarkTheme: appTheme.isDark,
                themeDeskHex: MailColor.hex(theme.inkDesk),
                themeLampHex: MailColor.hex(theme.inkLamp),
                themeTextHex: MailColor.hex(theme.text1),
                themeSignalHex: MailColor.hex(theme.signal),
                allowRemoteImages: allowsRemoteImages(item),
                showQuotedText: true,
                apiClient: store.api,
                cacheStore: store.cache,
                contentHeight: $originalHeight,
                onOpenURL: { url in _ = handle(url) }
            )
            .frame(height: originalHeight)
            .overlay(alignment: .top) { MXHairline(strong: true) }
            .overlay(alignment: .bottom) { MXHairline(strong: true) }
            .padding(.horizontal, -MXSpace.pageX)
        } else {
            Text("The original is not available for this issue.")
                .mxFont(.body)
                .foregroundStyle(theme.text2)
        }
    }

    private func endMatter(_ item: MxrReadingItem) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            MXHairline(strong: true)
                .padding(.top, MXSpace.l)
            MXWhyHereLine(
                modeGlyph: .reading,
                reason: MailText.reasonPhrase(item.why.isEmpty ? "you chose to read \(item.source)" : item.why),
                details: item.fades,
                onMoveEmail: { moveTarget = ReaderMoveTarget(senderRule: false) },
                onMoveSender: { moveTarget = ReaderMoveTarget(senderRule: true) }
            )
            if let nextItem {
                Button {
                    Task { await goNext() }
                } label: {
                    HStack {
                        Text("Next: \(nextItem.source.isEmpty ? nextItem.title : nextItem.source)")
                            .mxFont(.body)
                            .foregroundStyle(theme.text1)
                            .lineLimit(1)
                        Spacer()
                        MXIcon(.chevronRight, size: .meta)
                            .foregroundStyle(theme.text3)
                    }
                    .frame(minHeight: MXHit.min)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            MailFlowLayout(spacing: MXSpace.xs) {
                if let urlString = item.marginalia?.read_url, let url = URL(string: urlString) {
                    MXQuietButton("Open in Marginalia", glyph: .openExternal, tone: .signal) {
                        safariItem = MailURLItem(url: url)
                    }
                    .fixedSize()
                } else {
                    MXQuietButton("Send to Marginalia", glyph: .share, tone: .signal) {
                        Task { await sendToMarginalia(item) }
                    }
                    .fixedSize()
                }
                MXQuietButton("Later", glyph: .snooze, tone: .secondary) { Task { await later() } }
                    .fixedSize()
                MXQuietButton("Let go", glyph: .letGo, tone: .secondary) { Task { await letGo() } }
                    .fixedSize()
                MXQuietButton("Unsubscribe", glyph: .unsubscribe, tone: .secondary) { showsUnsubscribe = true }
                    .fixedSize()
            }
            .padding(.leading, -MXSpace.s)
            .disabled(isActing)
        }
    }

    @ToolbarContentBuilder
    private var topToolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .topBarTrailing) {
            Button {
                showsTextSheet = true
            } label: {
                MXIcon(.textSize, size: .toolbar)
            }
            .accessibilityLabel("Text size and theme")
            Menu {
                Button {
                    showsOriginal.toggle()
                } label: {
                    Label(showsOriginal ? "Article" : "Original", systemImage: MXGlyph.code.systemName)
                }
                if let item {
                    if let urlString = item.marginalia?.read_url, let url = URL(string: urlString) {
                        Button {
                            safariItem = MailURLItem(url: url)
                        } label: {
                            Label("Open in Marginalia", systemImage: MXGlyph.openExternal.systemName)
                        }
                    } else {
                        Button {
                            Task { await sendToMarginalia(item) }
                        } label: {
                            Label("Send to Marginalia", systemImage: MXGlyph.share.systemName)
                        }
                    }
                    Button {
                        onNavigate(.thread(threadID: item.thread_id))
                    } label: {
                        Label("Open the email", systemImage: MXGlyph.inbox.systemName)
                    }
                    if let link = item.url, let url = URL(string: link) {
                        ShareLink(item: url) {
                            Label("Share link", systemImage: MXGlyph.share.systemName)
                        }
                    }
                }
            } label: {
                MXIcon(.more, size: .toolbar)
            }
            .accessibilityLabel("More")
        }
    }

    @ToolbarContentBuilder
    private var bottomToolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .bottomBar) {
            Button {
                Task { await later() }
            } label: {
                Label("Later", systemImage: MXGlyph.snooze.systemName)
            }
            Spacer()
            Button {
                Task { await letGo() }
            } label: {
                Label("Let go", systemImage: MXGlyph.letGo.systemName)
            }
            Spacer()
            Button {
                showsUnsubscribe = true
            } label: {
                Label("Unsubscribe", systemImage: MXGlyph.unsubscribe.systemName)
            }
            Spacer()
            Button {
                Task { await goNext() }
            } label: {
                Label("Next", systemImage: MXGlyph.down.systemName)
            }
            .disabled(nextItem == nil && keys.count <= 1)
        }
    }

    private func allowsRemoteImages(_ item: MxrReadingItem) -> Bool {
        switch store.remoteImagePolicy {
        case .always: return true
        case .never: return false
        case .ask: return store.trustedImageSenders.contains(item.sender_email.lowercased())
        }
    }

    private func handle(_ url: URL) -> OpenURLAction.Result {
        if let address = MailText.addressFromMailto(url) {
            store.activeCompose = ComposeTrigger(kind: "new", initialTo: address)
            return .handled
        }
        if let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" {
            safariItem = MailURLItem(url: url)
            return .handled
        }
        return .systemAction
    }

    private func load() async {
        loadError = nil
        if store.isSampleMode {
            if let item = store.readingItem(forKey: currentKey) {
                detail = SampleMailboxProvider.readingDetail(for: item)
                pendingRestore = restorePoint(item.progress)
            } else {
                loadError = "This issue is no longer in Reading."
            }
            return
        }
        isLoading = true
        defer { isLoading = false }
        do {
            let fetched = try await store.api.fetchReadingItem(itemKey: currentKey)
            guard fetched.item.item_key == currentKey else { return }
            detail = fetched
            if fetched.paragraphs.isEmpty, let html = fetched.html, !html.isEmpty {
                showsOriginal = true
            }
            pendingRestore = restorePoint(fetched.item.progress)
        } catch {
            loadError = error.localizedDescription
        }
    }

    private func restorePoint(_ value: Double) -> Double? {
        value > 0.02 && value < 0.98 ? value : nil
    }

    private func progressLoop() async {
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            await saveProgress()
        }
    }

    private func saveProgress() async {
        guard !store.isSampleMode, currentDetail != nil else { return }
        let key = currentKey
        let value = progress
        guard abs(value - lastSavedProgress) >= 0.01 else { return }
        lastSavedProgress = value
        await store.api.recordReadingEngagement(itemKey: key, progress: value)
    }

    private func later() async {
        guard let item, !isActing else { return }
        isActing = true
        defer { isActing = false }
        await saveProgress()
        await store.readingLater(item, toLater: !item.on_later)
        await advanceAfterAction()
    }

    private func sendToMarginalia(_ item: MxrReadingItem) async {
        guard !isActing else { return }
        isActing = true
        defer { isActing = false }
        if let result = await store.sendReadingToMarginalia(item),
           let updated = result.marginalia,
           let current = detail,
           current.item.item_key == item.item_key {
            let i = current.item
            let refreshedItem = MxrReadingItem(
                item_key: i.item_key,
                account_id: i.account_id,
                message_id: i.message_id,
                thread_id: i.thread_id,
                kind: i.kind,
                shape: i.shape,
                title: i.title,
                standfirst: i.standfirst,
                source: i.source,
                sender_email: i.sender_email,
                words: i.words,
                minutes: i.minutes,
                url: i.url,
                domain: i.domain,
                arrived_at: i.arrived_at,
                why: i.why,
                fades: i.fades,
                on_later: i.on_later,
                progress: i.progress,
                opened: i.opened,
                finished: i.finished,
                marginalia: updated
            )
            detail = MxrReadingItemDetail(
                item: refreshedItem,
                paragraphs: current.paragraphs,
                html: current.html,
                minutes_left: current.minutes_left,
                pace_wpm: current.pace_wpm
            )
        }
    }

    private func letGo() async {
        guard let item, !isActing else { return }
        isActing = true
        defer { isActing = false }
        await saveProgress()
        await store.readingLetGo(item)
        await advanceAfterAction()
    }

    private func unsubscribed(_ result: MxrUnsubscribePurgeResult, name: String, issues: [MxrReadingItem]) async {
        await store.finishReadingUnsubscribe(result, name: name, issues: issues)
        let gone = Set(issues.map(\.item_key)).subtracting([currentKey])
        keys.removeAll { gone.contains($0) }
        index = position
        await advanceAfterAction()
    }

    private func goNext() async {
        await saveProgress()
        let next = position + 1
        guard keys.indices.contains(next) else {
            dismiss()
            return
        }
        await move(to: next, in: keys, forward: true)
    }

    private func advanceAfterAction() async {
        let current = position
        var remaining = keys
        if remaining.indices.contains(current) { remaining.remove(at: current) }
        let target: Int?
        switch store.afterAction {
        case .nextItem: target = current
        case .previousItem: target = current - 1
        case .backToList: target = nil
        }
        guard let target, remaining.indices.contains(target) else {
            keys = remaining
            dismiss()
            return
        }
        await move(to: target, in: remaining, forward: store.afterAction != .previousItem)
    }

    private func move(to target: Int, in list: [String], forward: Bool) async {
        let animator = MailAdvanceAnimator(reduceMotion: reduceMotion)
        await animator.run(offset: $advanceOffset, opacity: $advanceOpacity, forward: forward) {
            keys = list
            index = target
            currentKey = list[target]
            showsOriginal = false
            progress = 0
            lastSavedProgress = -1
            originalHeight = 480
            store.litRowID = list[target]
            scrollPosition.scrollTo(edge: .top)
        }
    }
}

private struct ReaderScrollMetrics: Equatable {
    let offset: CGFloat
    let maxOffset: CGFloat
}

private struct ReaderMoveTarget: Identifiable {
    let senderRule: Bool
    var id: String { senderRule ? "sender" : "email" }
}

private struct ReaderTextSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    @Binding var paperOverride: Bool
    @Binding var narrowColumn: Bool

    private enum ReaderWidth: Hashable { case narrow, wide }
    private enum ReaderTheme: Hashable { case followApp, paper }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: MXSpace.l) {
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    Text("TEXT SIZE")
                        .mxFont(.eyebrow)
                        .foregroundStyle(theme.text3)
                    HStack(spacing: MXSpace.m) {
                        Button {
                            store.readerFontOffset = max(store.readerFontOffset - 1, MXFontFactory.readerOffsetRange.lowerBound)
                        } label: {
                            Text("A")
                                .mxFont(.meta)
                                .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                        }
                        .buttonStyle(.mxSecondary)
                        .disabled(store.readerFontOffset <= MXFontFactory.readerOffsetRange.lowerBound)
                        .accessibilityLabel("Smaller text")
                        Slider(
                            value: Binding(
                                get: { Double(store.readerFontOffset) },
                                set: { store.readerFontOffset = Int($0.rounded()) }
                            ),
                            in: Double(MXFontFactory.readerOffsetRange.lowerBound)...Double(MXFontFactory.readerOffsetRange.upperBound),
                            step: 1
                        )
                        .tint(theme.signal)
                        .accessibilityLabel("Text size")
                        Button {
                            store.readerFontOffset = min(store.readerFontOffset + 1, MXFontFactory.readerOffsetRange.upperBound)
                        } label: {
                            Text("A")
                                .mxFont(.title)
                                .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                        }
                        .buttonStyle(.mxSecondary)
                        .disabled(store.readerFontOffset >= MXFontFactory.readerOffsetRange.upperBound)
                        .accessibilityLabel("Larger text")
                    }
                }
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    Text("LINE WIDTH")
                        .mxFont(.eyebrow)
                        .foregroundStyle(theme.text3)
                    MXSegmentedControl(
                        selection: Binding(
                            get: { narrowColumn ? ReaderWidth.narrow : ReaderWidth.wide },
                            set: { narrowColumn = $0 == .narrow }
                        ),
                        segments: [MXSegment(ReaderWidth.narrow, title: "Narrow"), MXSegment(ReaderWidth.wide, title: "Wide")]
                    )
                }
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    Text("READER THEME")
                        .mxFont(.eyebrow)
                        .foregroundStyle(theme.text3)
                    MXSegmentedControl(
                        selection: Binding(
                            get: { paperOverride ? ReaderTheme.paper : ReaderTheme.followApp },
                            set: { paperOverride = $0 == .paper }
                        ),
                        segments: [MXSegment(ReaderTheme.followApp, title: "Follow app"), MXSegment(ReaderTheme.paper, title: "Paper")]
                    )
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.l)
            .background(theme.inkOverlay.ignoresSafeArea())
            .mxInlineTitle("Reader")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(theme.signal)
                }
            }
        }
        .presentationDetents([.height(360), .medium])
        .presentationBackgroundInteraction(.enabled(upThrough: .height(360)))
    }
}
