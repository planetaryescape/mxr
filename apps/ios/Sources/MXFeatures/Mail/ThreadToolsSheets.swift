import SwiftUI
import UIKit

struct ThreadLabelsSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    let messageIDs: [String]
    let accountID: String
    let initial: Set<String>
    let onApplied: (Set<String>) -> Void

    @State private var selected: Set<String>
    @State private var added: [String] = []
    @State private var newLabel = ""
    @State private var isApplying = false
    @FocusState private var newLabelFocused: Bool

    init(messageIDs: [String], accountID: String, initial: Set<String>, onApplied: @escaping (Set<String>) -> Void) {
        self.messageIDs = messageIDs
        self.accountID = accountID
        self.initial = initial
        self.onApplied = onApplied
        self._selected = State(initialValue: initial)
    }

    private struct Option: Identifiable {
        let name: String
        let color: String?
        var id: String { name.lowercased() }
    }

    private var options: [Option] {
        let items = store.mailboxCache["inbox"]?.sidebar?.sections
            .first(where: { $0.id == "labels" })?.items ?? []
        var seen = Set<String>()
        var result: [Option] = []
        for item in items where item.accountId == nil || item.accountId == accountID {
            if seen.insert(item.label.lowercased()).inserted {
                result.append(Option(name: item.label, color: item.color))
            }
        }
        for name in initial.sorted() + added where seen.insert(name.lowercased()).inserted {
            result.append(Option(name: name, color: nil))
        }
        return result
    }

    private var toAdd: [String] {
        options.map(\.name).filter { selected.contains($0) && !initial.contains($0) }
    }

    private var toRemove: [String] {
        initial.sorted().filter { !selected.contains($0) }
    }

    private var hasChanges: Bool { !toAdd.isEmpty || !toRemove.isEmpty }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text("Labels apply to every message in this conversation.")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.vertical, MXSpace.s)
                    if options.isEmpty {
                        Text("No labels yet. Make one below.")
                            .mxFont(.body)
                            .foregroundStyle(theme.text2)
                            .padding(.horizontal, MXSpace.pageX)
                            .frame(minHeight: MXHit.min)
                    }
                    ForEach(options) { option in
                        optionRow(option)
                        MXHairline()
                            .padding(.leading, MXSpace.pageX)
                    }
                    newLabelRow
                }
                .padding(.bottom, MXSpace.l)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(theme.inkOverlay.ignoresSafeArea())
            .safeAreaInset(edge: .bottom, spacing: 0) {
                VStack(spacing: 0) {
                    MXHairline(strong: true)
                    MXPrimaryButton(isApplying ? "Applying..." : "Apply", fullWidth: true) {
                        Task { await apply() }
                    }
                    .disabled(!hasChanges || isApplying)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.vertical, MXSpace.s)
                }
                .background(theme.inkOverlay)
            }
            .mxInlineTitle("Labels")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                        .foregroundStyle(theme.text2)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationBackground(theme.inkOverlay)
        .interactiveDismissDisabled(isApplying)
    }

    private func optionRow(_ option: Option) -> some View {
        let isOn = selected.contains(option.name)
        return Button {
            if isOn {
                selected.remove(option.name)
            } else {
                selected.insert(option.name)
            }
        } label: {
            HStack(spacing: MXSpace.m) {
                MXLabelSquare(MailColor.label(option.color, fallback: theme.text3))
                    .frame(width: 24)
                Text(option.name)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .lineLimit(1)
                Spacer(minLength: MXSpace.s)
                if isOn {
                    MXIcon(.check, size: .row)
                        .foregroundStyle(theme.signal)
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .frame(minHeight: MXHit.min)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .accessibilityLabel(option.name)
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }

    private var newLabelRow: some View {
        HStack(spacing: MXSpace.s) {
            MXIcon(.label, size: .row)
                .foregroundStyle(theme.text3)
                .frame(width: 24)
            TextField("New label", text: $newLabel)
                .mxFont(.body)
                .foregroundStyle(theme.text1)
                .textInputAutocapitalization(.words)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .focused($newLabelFocused)
                .onSubmit { addNewLabel() }
            Button("Add") { addNewLabel() }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
                .disabled(newLabel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .padding(.horizontal, MXSpace.pageX)
        .frame(minHeight: MXHit.min)
    }

    private func addNewLabel() {
        let name = newLabel.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        if let existing = options.first(where: { $0.name.caseInsensitiveCompare(name) == .orderedSame }) {
            selected.insert(existing.name)
        } else {
            added.append(name)
            selected.insert(name)
        }
        newLabel = ""
        newLabelFocused = false
    }

    private func apply() async {
        guard hasChanges, !isApplying, !messageIDs.isEmpty else { return }
        isApplying = true
        defer { isApplying = false }
        let add = toAdd
        let remove = toRemove
        let summary: String
        if add.count == 1 && remove.isEmpty {
            summary = "Labelled \(add[0])"
        } else if remove.count == 1 && add.isEmpty {
            summary = "Removed label \(remove[0])"
        } else {
            summary = "Updated labels"
        }
        await store.modifyLabels(messageIDs: messageIDs, add: add, remove: remove, summary: summary)
        onApplied(selected)
        dismiss()
    }
}

struct ThreadSourceSheet: View {
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss

    let subject: String
    let messages: [MxrMessageRow]
    let bodies: [String: MxrMessageBody]

    @State private var format: ThreadSourceFormat = .html
    @State private var copied = false

    private var hasHTML: Bool {
        messages.contains { bodies[$0.id]?.text_html?.isEmpty == false }
    }

    private var source: String {
        ThreadSourceText.render(messages: messages, bodies: bodies, format: hasHTML ? format : .plain)
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if hasHTML {
                    MXSegmentedControl(
                        selection: $format,
                        segments: [
                            MXSegment(ThreadSourceFormat.html, title: "HTML"),
                            MXSegment(ThreadSourceFormat.plain, title: "Plain text")
                        ]
                    )
                    .accessibilityLabel("Source format")
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.vertical, MXSpace.s)
                }
                Text("Headers and bodies as the server stored them.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.bottom, MXSpace.s)
                MXHairline()
                ScrollView([.vertical]) {
                    Text(source)
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text1)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.vertical, MXSpace.m)
                }
            }
            .background(theme.inkOverlay.ignoresSafeArea())
            .mxInlineTitle("Original source")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                        .foregroundStyle(theme.text2)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        UIPasteboard.general.string = source
                        MXHaptics.shared.codeCopied()
                        copied = true
                    } label: {
                        Label(copied ? "Copied" : "Copy", systemImage: (copied ? MXGlyph.check : MXGlyph.copy).systemName)
                            .labelStyle(.titleAndIcon)
                            .mxFont(.control)
                    }
                    .foregroundStyle(theme.signal)
                    .accessibilityLabel(copied ? "Copied source" : "Copy source")
                }
            }
            .onChange(of: format) { _, _ in copied = false }
        }
        .presentationDetents([.large])
        .presentationBackground(theme.inkOverlay)
    }
}

enum ThreadSourceFormat: String, Hashable {
    case html
    case plain
}

enum ThreadSourceText {
    static func render(messages: [MxrMessageRow], bodies: [String: MxrMessageBody], format: ThreadSourceFormat) -> String {
        messages.map { row in
            var lines = headerLines(row)
            let body = bodies[row.id]
            let text: String
            switch format {
            case .html:
                text = body?.text_html ?? body?.text_plain ?? row.snippet
            case .plain:
                text = body?.text_plain ?? row.snippet
            }
            lines.append("")
            lines.append(text)
            return lines.joined(separator: "\n")
        }
        .joined(separator: "\n\n" + String(repeating: "=", count: 32) + "\n\n")
    }

    static func headerLines(_ row: MxrMessageRow) -> [String] {
        var lines: [String] = []
        if let detail = row.sender_detail, detail.contains("@"), detail != row.sender {
            lines.append("From: \(row.sender) <\(ComposeAddress.bare(detail))>")
        } else {
            lines.append("From: \(row.sender)")
        }
        if !row.to.isEmpty { lines.append("To: \(addresses(row.to))") }
        if !row.cc.isEmpty { lines.append("Cc: \(addresses(row.cc))") }
        lines.append("Date: \(row.date_full.isEmpty ? MXDate.received(row.date) : row.date_full)")
        lines.append("Subject: \(row.subject.isEmpty ? "No subject" : row.subject)")
        if !row.provider_id.isEmpty { lines.append("Message-ID: \(row.provider_id)") }
        return lines
    }

    static func addresses(_ list: [MxrAddress]) -> String {
        list.map { address in
            if let name = address.name, !name.isEmpty, name != address.email {
                return "\(name) <\(address.email)>"
            }
            return address.email
        }
        .joined(separator: ", ")
    }
}

@MainActor
enum ThreadPrinter {
    static func present(subject: String, messages: [MxrMessageRow], bodies: [String: MxrMessageBody]) -> Bool {
        guard UIPrintInteractionController.isPrintingAvailable, !messages.isEmpty else { return false }
        let info = UIPrintInfo(dictionary: nil)
        info.outputType = .general
        info.jobName = subject
        let formatter = UIMarkupTextPrintFormatter(markupText: markup(subject: subject, messages: messages, bodies: bodies))
        formatter.perPageContentInsets = UIEdgeInsets(top: 36, left: 36, bottom: 36, right: 36)
        let controller = UIPrintInteractionController.shared
        controller.printInfo = info
        controller.printFormatter = formatter
        return controller.present(animated: true, completionHandler: nil)
    }

    static func markup(subject: String, messages: [MxrMessageRow], bodies: [String: MxrMessageBody]) -> String {
        var html = "<html><head><meta charset=\"utf-8\"><style>"
        html += "body{font-family:-apple-system,Helvetica,sans-serif;font-size:11pt;line-height:1.45;}"
        html += "h1{font-size:16pt;margin:0 0 12pt 0;}"
        html += ".meta{font-size:9pt;margin:0 0 8pt 0;}"
        html += ".message{margin:0 0 18pt 0;padding:0 0 12pt 0;border-bottom:0.5pt solid #999999;}"
        html += "pre{white-space:pre-wrap;font-family:-apple-system,Helvetica,sans-serif;font-size:11pt;}"
        html += "img{max-width:100%;}"
        html += "</style></head><body>"
        html += "<h1>\(escape(subject))</h1>"
        for row in messages {
            html += "<div class=\"message\"><div class=\"meta\">"
            html += ThreadSourceText.headerLines(row)
                .filter { !$0.hasPrefix("Message-ID:") }
                .map(escape)
                .joined(separator: "<br>")
            html += "</div>"
            let body = bodies[row.id]
            if let rich = body?.text_html, !rich.isEmpty {
                html += "<div>\(rich)</div>"
            } else {
                html += "<pre>\(escape(body?.text_plain ?? row.snippet))</pre>"
            }
            html += "</div>"
        }
        html += "</body></html>"
        return html
    }

    static func escape(_ text: String) -> String {
        text
            .replacingOccurrences(of: "&", with: "&amp;")
            .replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;")
            .replacingOccurrences(of: "\"", with: "&quot;")
    }
}
