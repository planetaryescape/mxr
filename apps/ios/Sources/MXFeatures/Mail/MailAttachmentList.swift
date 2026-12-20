import QuickLook
import SwiftUI

struct MailAttachmentList: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize
    let messageID: String
    let attachments: [MxrAttachmentMeta]

    @State private var busyAttachmentID: String?
    @State private var preview: StagedMailAttachment?
    @State private var shareItem: StagedMailAttachment?
    @State private var showsShare = false
    @State private var export: StagedMailAttachment?
    @State private var showsExport = false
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
                        preview = await fetch(file)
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
                            guard let file = await fetch(file) else { return }
                            shareItem = file
                            showsShare = true
                        }
                    } label: {
                        Label("Share", systemImage: MXGlyph.share.systemName)
                    }
                    Button {
                        Task {
                            guard let file = await fetch(file) else { return }
                            export = file
                            showsExport = true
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
        .quickLookPreview(Binding(get: { preview?.url }, set: { if $0 == nil { preview = nil } }))
        .sheet(isPresented: $showsShare, onDismiss: finishSharing) {
            if let shareItem {
                MailShareSheet(items: [shareItem.url])
                    .presentationDetents([.medium, .large])
            }
        }
        .fileMover(isPresented: $showsExport, file: export?.url) { result in
            finishExport()
            switch result {
            case .success(let url):
                store.showToast(UndoToastState(message: "Saved \(url.lastPathComponent) to Files", glyphName: MXGlyph.folder.systemName, canUndo: false))
            case .failure(let error):
                if (error as? CocoaError)?.code != .userCancelled {
                    attachmentError = "Could not save the file. \(error.localizedDescription)"
                }
            }
        } onCancellation: {
            finishExport()
        }
        .onChange(of: store.credentials?.cacheNamespace) { _, _ in
            preview = nil
            showsShare = false
            finishSharing()
            showsExport = false
            finishExport()
        }
    }

    private func finishSharing() {
        shareItem?.discard()
        shareItem = nil
    }

    private func finishExport() {
        export?.discard()
        export = nil
    }

    private func fetch(_ file: MxrAttachmentMeta) async -> StagedMailAttachment? {
        guard busyAttachmentID == nil, let profile = DraftProfile(store: store) else { return nil }
        attachmentError = nil
        if store.isSampleMode {
            attachmentError = "Sample mail has no real files to open."
            return nil
        }
        busyAttachmentID = file.id
        defer { busyAttachmentID = nil }
        do {
            let (data, filename, _) = try await profile.api.downloadAttachment(messageID: messageID, attachmentID: file.id)
            guard !Task.isCancelled, profile.store != nil else { return nil }
            return try StagedMailAttachment(data: data, name: filename.isEmpty ? file.filename : filename)
        } catch {
            MXHaptics.shared.failure()
            attachmentError = "Could not open \(file.filename). \(error.localizedDescription)"
            return nil
        }
    }
}

final class StagedMailAttachment {
    let url: URL
    private let folder: URL

    private static func directory(in base: URL) -> URL {
        base.appendingPathComponent("mxr-attachments", isDirectory: true)
    }

    static func clearTemporaryCopies(in base: URL = FileManager.default.temporaryDirectory) {
        try? FileManager.default.removeItem(at: directory(in: base))
    }

    init(data: Data, name: String, in base: URL = FileManager.default.temporaryDirectory) throws {
        let folder = Self.directory(in: base).appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let url = folder.appendingPathComponent(Self.safeName(name))
        do {
            try data.write(to: url, options: [.atomic, .completeFileProtection])
        } catch {
            try? FileManager.default.removeItem(at: folder)
            throw error
        }
        self.folder = folder
        self.url = url
    }

    deinit {
        discard()
    }

    func discard() {
        try? FileManager.default.removeItem(at: folder)
    }

    private static func safeName(_ name: String) -> String {
        let cleaned = name
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: ":", with: "_")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return cleaned.isEmpty || cleaned == "." || cleaned == ".." ? "attachment" : cleaned
    }
}
