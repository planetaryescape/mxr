import QuickLook
import SwiftUI

struct MailAttachmentList: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize
    let messageID: String
    let attachments: [MxrAttachmentMeta]

    @State private var busyAttachmentID: String?
    @State private var previewURL: URL?
    @State private var shareItem: MailURLItem?
    @State private var exportURL: URL?
    @State private var attachmentError: String?

    init(messageID: String, attachments: [MxrAttachmentMeta]) {
        self.messageID = messageID
        self.attachments = attachments
    }

    init(message: MxrConversationMessage) {
        self.init(messageID: message.message_id, attachments: message.attachments.map {
            MxrAttachmentMeta(id: $0.id, filename: $0.filename, mime_type: "", size_bytes: $0.size_bytes)
        })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            ForEach(attachments) { file in
                Button {
                    Task {
                        if let url = await fetch(file) { previewURL = url }
                    }
                } label: {
                    HStack(spacing: MXSpace.m) {
                        MXIcon(file.mime_type.lowercased().hasPrefix("text/calendar") ? .calendar : .attachment, size: .row)
                            .foregroundStyle(theme.signal)
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: MXSpace.xxs) {
                            Text(file.filename.isEmpty ? "Attachment" : file.filename)
                                .mxFont(.control)
                                .foregroundStyle(theme.text1)
                                .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                                .truncationMode(.middle)
                                .multilineTextAlignment(.leading)
                            Text(MailText.bytes(file.size_bytes))
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                        }
                        Spacer(minLength: 0)
                        if busyAttachmentID == file.id {
                            ProgressView().tint(theme.text2)
                        } else {
                            MXIcon(.chevronRight, size: .meta)
                                .foregroundStyle(theme.text3)
                                .accessibilityHidden(true)
                        }
                    }
                    .padding(.horizontal, MXSpace.m)
                    .padding(.vertical, MXSpace.s)
                    .frame(minHeight: MXHit.min)
                    .background(theme.inkLamp)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.mxRow)
                .clipShape(RoundedRectangle(cornerRadius: MXRadius.control))
                .disabled(busyAttachmentID != nil)
                .contextMenu {
                    Button {
                        Task {
                            if let url = await fetch(file) { shareItem = MailURLItem(url: url) }
                        }
                    } label: {
                        Label("Share", systemImage: MXGlyph.share.systemName)
                    }
                    Button {
                        Task {
                            if let url = await fetch(file) { exportURL = url }
                        }
                    } label: {
                        Label("Save to Files", systemImage: MXGlyph.folder.systemName)
                    }
                }
                .accessibilityHint("Opens a preview. Long press to share or save.")
            }
            if let attachmentError {
                Text(attachmentError)
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .quickLookPreview($previewURL)
        .sheet(item: $shareItem) { item in
            MailShareSheet(items: [item.url])
                .presentationDetents([.medium, .large])
        }
        .fileMover(
            isPresented: Binding(get: { exportURL != nil }, set: { if !$0 { exportURL = nil } }),
            file: exportURL
        ) { result in
            switch result {
            case .success(let url):
                store.showToast(UndoToastState(message: "Saved \(url.lastPathComponent) to Files", glyphName: MXGlyph.folder.systemName, canUndo: false))
            case .failure(let error):
                if (error as? CocoaError)?.code != .userCancelled {
                    attachmentError = "Could not save the file. \(error.localizedDescription)"
                }
            }
        }
    }

    private func fetch(_ file: MxrAttachmentMeta) async -> URL? {
        guard busyAttachmentID == nil else { return nil }
        attachmentError = nil
        if store.isSampleMode {
            attachmentError = "Sample mail has no real files to open."
            return nil
        }
        busyAttachmentID = file.id
        defer { busyAttachmentID = nil }
        do {
            let (data, filename, _) = try await store.api.downloadAttachment(messageID: messageID, attachmentID: file.id)
            let folder = FileManager.default.temporaryDirectory
                .appendingPathComponent("mxr-attachments", isDirectory: true)
                .appendingPathComponent(UUID().uuidString, isDirectory: true)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let url = folder.appendingPathComponent(ThreadFiles.safeName(filename.isEmpty ? file.filename : filename))
            try data.write(to: url, options: .atomic)
            return url
        } catch {
            MXHaptics.shared.failure()
            attachmentError = "Could not open \(file.filename). \(error.localizedDescription)"
            return nil
        }
    }
}

private enum ThreadFiles {
    static func safeName(_ name: String) -> String {
        let cleaned = name
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: ":", with: "_")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return cleaned.isEmpty || cleaned == "." || cleaned == ".." ? "attachment" : cleaned
    }
}
