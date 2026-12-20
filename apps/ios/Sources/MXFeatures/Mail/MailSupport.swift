import Foundation
import SwiftUI
import UIKit

enum MailColor {
    static func hex(_ color: Color) -> String {
        let resolved = UIColor(color)
        var red: CGFloat = 0
        var green: CGFloat = 0
        var blue: CGFloat = 0
        var alpha: CGFloat = 0
        resolved.getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        let parts = [red, green, blue].map { component -> String in
            let value = Int((min(max(component, 0), 1) * 255).rounded())
            let digits = String(value, radix: 16)
            return digits.count == 1 ? "0" + digits : digits
        }
        return "#" + parts.joined()
    }

    static func label(_ hex: String?, fallback: Color) -> Color {
        guard let hex else { return fallback }
        let cleaned = hex.trimmingCharacters(in: CharacterSet(charactersIn: "# "))
        guard cleaned.count == 6, let value = UInt32(cleaned, radix: 16) else { return fallback }
        return Color(mxHex: value)
    }
}

enum MailText {
    static func bytes(_ count: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: count), countStyle: .file)
    }

    static func reasonPhrase(_ reason: String) -> String {
        let trimmed = reason.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let first = trimmed.first else { return trimmed }
        let rest = trimmed.dropFirst()
        if let second = rest.first, second.isUppercase { return trimmed }
        return first.lowercased() + rest
    }

    static func plural(_ count: Int, _ singular: String, _ pluralForm: String? = nil) -> String {
        "\(count) \(count == 1 ? singular : (pluralForm ?? singular + "s"))"
    }

    static func iso(_ date: Date) -> String {
        ISO8601DateFormatter().string(from: date)
    }

    static func linkified(_ text: String, linkColor: Color) -> AttributedString {
        var attributed = AttributedString(text)
        guard let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue) else {
            return attributed
        }
        let ns = text as NSString
        let matches = detector.matches(in: text, range: NSRange(location: 0, length: ns.length))
        for match in matches {
            guard let url = match.url,
                  let stringRange = Range(match.range, in: text),
                  let lower = AttributedString.Index(stringRange.lowerBound, within: attributed),
                  let upper = AttributedString.Index(stringRange.upperBound, within: attributed) else { continue }
            attributed[lower..<upper].link = url
            attributed[lower..<upper].foregroundColor = linkColor
            attributed[lower..<upper].underlineStyle = .single
        }
        return attributed
    }

    static func inlineMarkdown(_ text: String, linkColor: Color) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        guard var parsed = try? AttributedString(markdown: text, options: options) else {
            return linkified(text, linkColor: linkColor)
        }
        for run in parsed.runs where run.link != nil {
            parsed[run.range].foregroundColor = linkColor
            parsed[run.range].underlineStyle = .single
        }
        return parsed
    }

    static func safetyKind(_ kind: String) -> String {
        let spaced = kind.replacingOccurrences(of: "_", with: " ")
        guard let first = spaced.first else { return "Finding" }
        return first.uppercased() + spaced.dropFirst()
    }

    static func addressFromMailto(_ url: URL) -> String? {
        guard url.scheme?.lowercased() == "mailto" else { return nil }
        let raw = url.absoluteString.dropFirst("mailto:".count)
        let address = raw.split(separator: "?", maxSplits: 1).first.map(String.init) ?? ""
        let decoded = address.removingPercentEncoding ?? address
        return decoded.isEmpty ? nil : decoded
    }
}

struct PlainBodyParts {
    let visible: String
    let quoted: String?
    let quotedLineCount: Int

    static func split(_ text: String) -> PlainBodyParts {
        let normalized = text.replacingOccurrences(of: "\r\n", with: "\n")
        let lines = normalized.components(separatedBy: "\n")
        var cut: Int?
        for (index, line) in lines.enumerated() {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            let isAttribution = trimmed.hasPrefix("On ") && trimmed.hasSuffix("wrote:")
            let isForwardMarker = trimmed.hasPrefix(String(repeating: "-", count: 5) + "Original Message")
            let startsQuote = trimmed.hasPrefix(">") && lines[index...].allSatisfy { candidate in
                let c = candidate.trimmingCharacters(in: .whitespaces)
                return c.isEmpty || c.hasPrefix(">")
            }
            if isAttribution || isForwardMarker || startsQuote {
                cut = index
                break
            }
        }
        guard let cut, cut > 0 else {
            return PlainBodyParts(visible: normalized.trimmingCharacters(in: .whitespacesAndNewlines), quoted: nil, quotedLineCount: 0)
        }
        let visible = lines[..<cut].joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        let quotedLines = Array(lines[cut...])
        let quoted = quotedLines.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        let count = quotedLines.filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }.count
        return PlainBodyParts(visible: visible, quoted: quoted.isEmpty ? nil : quoted, quotedLineCount: count)
    }
}

enum MailMode {
    static func glyph(_ mode: String) -> MXGlyph {
        switch mode {
        case "messages": .messages
        case "todo", "todos": .todo
        case "updates": .updates
        case "reading": .reading
        case "archive", "records": .archive
        default: .inbox
        }
    }
}

struct MailURLItem: Identifiable {
    let url: URL
    var id: String { url.absoluteString }
}

struct MailShareSheet: UIViewControllerRepresentable {
    let items: [Any]

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }

    func updateUIViewController(_ uiViewController: UIActivityViewController, context: Context) {}
}

struct MailFlowLayout: Layout {
    var spacing: CGFloat = MXSpace.xs
    var lineSpacing: CGFloat = MXSpace.xs

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var lineHeight: CGFloat = 0
        var widest: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(ProposedViewSize(width: maxWidth, height: nil))
            if x > 0 && x + size.width > maxWidth {
                y += lineHeight + lineSpacing
                x = 0
                lineHeight = 0
            }
            x += size.width + spacing
            lineHeight = max(lineHeight, size.height)
            widest = max(widest, x - spacing)
        }
        return CGSize(width: proposal.width ?? widest, height: y + lineHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var lineHeight: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(ProposedViewSize(width: bounds.width, height: nil))
            if x > bounds.minX && x + size.width > bounds.maxX {
                y += lineHeight + lineSpacing
                x = bounds.minX
                lineHeight = 0
            }
            subview.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: min(size.width, bounds.width), height: size.height))
            x += size.width + spacing
            lineHeight = max(lineHeight, size.height)
        }
    }
}

struct MailAdvanceModifier: ViewModifier {
    let offset: CGFloat
    let opacity: Double

    func body(content: Content) -> some View {
        content
            .offset(x: offset)
            .opacity(opacity)
    }
}

@MainActor
struct MailAdvanceAnimator {
    let reduceMotion: Bool

    func run(
        offset: Binding<CGFloat>,
        opacity: Binding<Double>,
        forward: Bool,
        swap: @escaping @MainActor () -> Void
    ) async {
        if reduceMotion {
            withAnimation(.linear(duration: MXMotion.fast / 2)) { opacity.wrappedValue = 0 }
            try? await Task.sleep(for: .seconds(MXMotion.fast / 2))
            swap()
            withAnimation(.linear(duration: MXMotion.fast / 2)) { opacity.wrappedValue = 1 }
            return
        }
        let shift = MXMotion.autoAdvanceShift * (forward ? 1 : -1)
        withAnimation(MXMotion.easeIn(duration: MXMotion.base)) {
            offset.wrappedValue = -shift
            opacity.wrappedValue = 0
        }
        try? await Task.sleep(for: .seconds(MXMotion.base))
        var transaction = Transaction()
        transaction.disablesAnimations = true
        withTransaction(transaction) {
            swap()
            offset.wrappedValue = shift
        }
        withAnimation(MXMotion.easeOut(duration: MXMotion.base)) {
            offset.wrappedValue = 0
            opacity.wrappedValue = 1
        }
    }
}

extension AppStore {
    var allReadingItems: [MxrReadingItem] {
        guard let data = readingData else { return [] }
        return data.bands.flatMap(\.items) + data.later
    }

    func readingItem(forKey key: String) -> MxrReadingItem? {
        allReadingItems.first { $0.item_key == key }
    }

    func removeReadingItem(_ key: String) {
        guard let data = readingData else { return }
        let wasLater = data.later.contains { $0.item_key == key }
        readingData = MxrReadingEditionData(
            generated_at: data.generated_at,
            header: data.header,
            bands: data.bands.map { band in
                MxrReadingBandGroup(band: band.band, label: band.label, note: band.note, items: band.items.filter { $0.item_key != key })
            },
            later: data.later.filter { $0.item_key != key },
            later_count: wasLater ? (data.later_count > 0 ? data.later_count - 1 : 0) : data.later_count,
            pace_wpm: data.pace_wpm,
            empty: data.empty
        )
    }

    func moveReadingItem(_ key: String, toLater: Bool) {
        guard let data = readingData, let item = readingItem(forKey: key) else { return }
        let moved = item.withLater(toLater)
        let alreadyLater = data.later.contains { $0.item_key == key }
        var bands = data.bands.map { band in
            MxrReadingBandGroup(band: band.band, label: band.label, note: band.note, items: band.items.filter { $0.item_key != key })
        }
        var later = data.later.filter { $0.item_key != key }
        var laterCount = data.later_count
        if toLater {
            later.insert(moved, at: 0)
            if !alreadyLater { laterCount += 1 }
        } else {
            if alreadyLater && laterCount > 0 { laterCount -= 1 }
            if bands.isEmpty {
                bands = [MxrReadingBandGroup(band: "since_last_visit", label: "Tonight's edition", items: [moved])]
            } else {
                let first = bands[0]
                bands[0] = MxrReadingBandGroup(band: first.band, label: first.label, note: first.note, items: [moved] + first.items)
            }
        }
        readingData = MxrReadingEditionData(
            generated_at: data.generated_at,
            header: data.header,
            bands: bands,
            later: later,
            later_count: laterCount,
            pace_wpm: data.pace_wpm,
            empty: data.empty
        )
    }

    func reloadReading() async {
        guard let creds = credentials, !creds.isSampleMode else { return }
        if let fresh = try? await api.fetchReading(accountID: selectedAccountID) {
            readingData = fresh
            await cache.saveSnapshot(fresh, key: "reading", namespace: creds.cacheNamespace)
        }
    }

    func readingLater(_ item: MxrReadingItem, toLater: Bool) async {
        moveReadingItem(item.item_key, toLater: toLater)
        let name = item.source.isEmpty ? item.title : item.source
        let message = toLater ? "Saved to Later: \(name)" : "Back in tonight's edition: \(name)"
        if isSampleMode {
            showToast(UndoToastState(message: message, glyphName: MXGlyph.snooze.systemName) { [weak self] in
                self?.moveReadingItem(item.item_key, toLater: !toLater)
            })
            return
        }
        do {
            try await api.setReadingLater(itemKeys: [item.item_key], later: toLater)
            showToast(UndoToastState(message: message, glyphName: MXGlyph.snooze.systemName) { [weak self] in
                guard let self else { return }
                self.moveReadingItem(item.item_key, toLater: !toLater)
                try? await self.api.setReadingLater(itemKeys: [item.item_key], later: !toLater)
                await self.reloadReading()
            })
        } catch {
            moveReadingItem(item.item_key, toLater: !toLater)
            MXHaptics.shared.failure()
            showToast(UndoToastState(message: "Could not move this issue. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
        }
    }

    func sendReadingToMarginalia(_ item: MxrReadingItem) async -> MxrMarginaliaSend? {
        if isSampleMode {
            showToast(UndoToastState(message: "Sent to Marginalia.", glyphName: MXGlyph.share.systemName, canUndo: false))
            return nil
        }
        do {
            let result = try await api.sendReadingToMarginalia(itemKey: item.item_key, dryRun: false)
            let message = result.copy.trimmingCharacters(in: .whitespacesAndNewlines)
            showToast(UndoToastState(
                message: message.isEmpty ? "Sent to Marginalia." : message,
                glyphName: MXGlyph.share.systemName,
                canUndo: false
            ))
            await reloadReading()
            return result
        } catch {
            MXHaptics.shared.failure()
            showToast(UndoToastState(
                message: "Could not send to Marginalia. \(error.localizedDescription)",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
            return nil
        }
    }

    func readingLetGo(_ item: MxrReadingItem) async {
        removeReadingItem(item.item_key)
        let name = item.source.isEmpty ? item.title : item.source
        if isSampleMode {
            showToast(UndoToastState(message: "Let go: \(name)", glyphName: MXGlyph.letGo.systemName) { [weak self] in
                self?.enterSampleMode()
            })
            return
        }
        do {
            let result = try await api.markModeDone(mode: "reading", threadIDs: [item.thread_id])
            let mutationID = result.mutation_id
            showToast(UndoToastState(message: "Let go: \(name)", glyphName: MXGlyph.letGo.systemName, canUndo: mutationID != nil) { [weak self] in
                guard let self, let mutationID else { return }
                _ = try? await self.api.undoMutation(mutationID: mutationID)
                await self.reloadReading()
            })
        } catch {
            await reloadReading()
            MXHaptics.shared.failure()
            showToast(UndoToastState(message: "Could not let this issue go. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
        }
    }

    func readingIssues(from item: MxrReadingItem) -> [MxrReadingItem] {
        let same = allReadingItems.filter {
            $0.account_id == item.account_id && $0.sender_email.caseInsensitiveCompare(item.sender_email) == .orderedSame
        }
        return same.contains { $0.item_key == item.item_key } ? same : [item] + same
    }

    func readingUnsubscribeTarget(_ item: MxrReadingItem) -> UnsubscribeTarget {
        UnsubscribeTarget(
            address: item.sender_email,
            name: item.source.isEmpty ? item.sender_email : item.source,
            accountID: item.account_id
        )
    }

    func finishReadingUnsubscribe(_ result: MxrUnsubscribePurgeResult, name: String, issues: [MxrReadingItem]) async {
        for issue in issues { removeReadingItem(issue.item_key) }
        var seen = Set<String>()
        let threadIDs = issues.map(\.thread_id).filter { seen.insert($0).inserted }
        var readingMutationID: String?
        var note: String?
        if !threadIDs.isEmpty {
            do {
                readingMutationID = try await api.markModeDone(mode: "reading", threadIDs: threadIDs).mutation_id
            } catch {
                await reloadReading()
                note = "The issues stay in Reading. \(error.localizedDescription)"
            }
        }
        announceUnsubscribe(result, name: name, readingMutationID: readingMutationID, note: note)
    }

    func mailboxKey(lensKind: String, labelID: String?) -> String {
        labelID.map { "\(lensKind):\($0)" } ?? lensKind
    }

    func removeThreadsFromMailboxes(_ threadIDs: Set<String>, only mailbox: String? = nil) {
        guard !threadIDs.isEmpty else { return }
        for (key, response) in mailboxCache {
            if let mailbox, key != mailbox, !key.hasPrefix(mailbox + ":") { continue }
            var removed: UInt32 = 0
            var total = response.mailbox.counts.total
            var unread = response.mailbox.counts.unread
            let groups = response.mailbox.groups.compactMap { group -> MxrMessageGroup? in
                let rows = group.rows.filter { row in
                    guard threadIDs.contains(row.thread_id) else { return true }
                    removed += 1
                    let messages = isSampleMode ? 1 : UInt64(row.allMessageIDs.count)
                    total -= min(total, messages)
                    if row.unread && unread > 0 { unread -= 1 }
                    return false
                }
                return rows.isEmpty ? nil : MxrMessageGroup(id: group.id, label: group.label, rows: rows)
            }
            guard removed > 0 else { continue }
            mailboxCache[key] = MxrMailboxResponse(
                sidebar: response.sidebar,
                mailbox: MxrMailboxPage(
                    lensLabel: response.mailbox.lensLabel,
                    view: response.mailbox.view,
                    counts: MxrMailboxCounts(unread: min(total, unread), total: total),
                    has_more: response.mailbox.has_more,
                    next_offset: response.mailbox.next_offset.map { $0 - min($0, removed) },
                    groups: groups
                )
            )
        }
    }

    func setThreadReadLocally(_ threadID: String, read: Bool) {
        updateThread(threadID, unread: !read)
    }

    func setThreadStarLocally(_ threadID: String, starredIDs: [String]) {
        if starredIDs.isEmpty { removeThreadsFromMailboxes([threadID], only: "starred") }
        updateThread(threadID, starredIDs: starredIDs)
    }

    private func updateThread(_ threadID: String, unread: Bool? = nil, starredIDs: [String]? = nil) {
        for (key, response) in mailboxCache {
            var changed = false
            var counts = response.mailbox.counts
            let groups = response.mailbox.groups.map { group -> MxrMessageGroup in
                let rows = group.rows.map { row -> MxrMessageRow in
                    guard row.thread_id == threadID else { return row }
                    if let unread, unread != row.unread {
                        let previous = counts.unread
                        let increased = previous < counts.total ? previous + 1 : counts.total
                        let updated = unread ? increased : max(previous, 1) - 1
                        counts = MxrMailboxCounts(unread: updated, total: counts.total)
                    }
                    changed = true
                    return row.with(unread: unread ?? row.unread, starredIDs: starredIDs)
                }
                return MxrMessageGroup(id: group.id, label: group.label, rows: rows)
            }
            guard changed else { continue }
            mailboxCache[key] = MxrMailboxResponse(
                sidebar: response.sidebar,
                mailbox: MxrMailboxPage(
                    lensLabel: response.mailbox.lensLabel,
                    view: response.mailbox.view,
                    counts: counts,
                    has_more: response.mailbox.has_more,
                    next_offset: response.mailbox.next_offset,
                    groups: groups
                )
            )
        }
    }

    func messageIDs(forThread threadID: String) -> [String] {
        for response in mailboxCache.values {
            for group in response.mailbox.groups {
                if let row = group.rows.first(where: { $0.thread_id == threadID }) {
                    return row.allMessageIDs
                }
            }
        }
        return []
    }
}

extension MxrReadingItem {
    func withLater(_ flag: Bool) -> MxrReadingItem {
        MxrReadingItem(
            item_key: item_key,
            account_id: account_id,
            message_id: message_id,
            thread_id: thread_id,
            kind: kind,
            shape: shape,
            title: title,
            standfirst: standfirst,
            source: source,
            sender_email: sender_email,
            words: words,
            minutes: minutes,
            url: url,
            domain: domain,
            arrived_at: arrived_at,
            why: why,
            fades: fades,
            on_later: flag,
            progress: progress,
            opened: opened,
            finished: finished
        )
    }
}

extension MxrMessageRow {
    func with(unread: Bool, starredIDs: [String]?) -> MxrMessageRow {
        MxrMessageRow(
            id: id,
            kind: kind,
            account_id: account_id,
            thread_id: thread_id,
            provider_id: provider_id,
            sender: sender,
            sender_detail: sender_detail,
            subject: subject,
            snippet: snippet,
            date: date,
            date_label: date_label,
            date_full: date_full,
            date_relative: date_relative,
            to: to,
            cc: cc,
            bcc: bcc,
            labels: labels,
            unread: unread,
            starred: starredIDs.map { !$0.isEmpty } ?? starred,
            has_attachments: has_attachments,
            message_count: message_count,
            message_ids: message_ids,
            starred_message_ids: starredIDs ?? starred_message_ids,
            participants: participants
        )
    }
}
