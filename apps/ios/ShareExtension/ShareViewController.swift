import SwiftUI
import UIKit
import UniformTypeIdentifiers

@objc(ShareViewController)
final class ShareViewController: UIViewController {
    private var hostingController: UIHostingController<ShareHandoffView>?
    private var handoffURL: URL?
    private var state = ShareViewState()

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear
        let root = ShareHandoffView(
            state: state,
            onOpen: { [weak self] in self?.triggerOpen() },
            onCancel: { [weak self] in self?.cancelShare() }
        )
        let host = UIHostingController(rootView: root)
        host.view.backgroundColor = .clear
        addChild(host)
        view.addSubview(host.view)
        host.view.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            host.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            host.view.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            host.view.topAnchor.constraint(equalTo: view.topAnchor),
            host.view.bottomAnchor.constraint(equalTo: view.bottomAnchor)
        ])
        host.didMove(toParent: self)
        hostingController = host

        Task { [weak self] in
            await self?.processSharedItems()
        }
    }

    private func processSharedItems() async {
        guard let extensionItems = extensionContext?.inputItems as? [NSExtensionItem], !extensionItems.isEmpty else {
            state.phase = .failed("Nothing was shared to mxr.")
            return
        }

        var subjectCandidates: [String] = []
        var bodyParts: [String] = []
        var files: [MXSharedCompose.InputFile] = []
        var warnings: [String] = []

        for item in extensionItems {
            if let title = item.attributedTitle?.string.trimmingCharacters(in: .whitespacesAndNewlines),
               !title.isEmpty,
               !subjectCandidates.contains(title) {
                subjectCandidates.append(title)
            }
            if let content = item.attributedContentText?.string.trimmingCharacters(in: .whitespacesAndNewlines),
               !content.isEmpty,
               !bodyParts.contains(content) {
                bodyParts.append(content)
            }
            for provider in item.attachments ?? [] {
                let extracted = await ShareItemExtractor.extract(from: UncheckedProviderBox(provider), fallbackIndex: files.count + 1)
                switch extracted {
                case .file(let file):
                    files.append(file)
                case .webURL(let url):
                    let text = url.absoluteString
                    if !bodyParts.contains(text) {
                        bodyParts.append(text)
                    }
                case .text(let text):
                    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !trimmed.isEmpty && !bodyParts.contains(trimmed) {
                        bodyParts.append(trimmed)
                    }
                case .warning(let message):
                    warnings.append(message)
                case .empty:
                    break
                }
            }
        }

        let subject: String?
        if let firstTitle = subjectCandidates.first {
            subject = firstTitle
        } else if files.count == 1 && bodyParts.isEmpty {
            subject = (files[0].filename as NSString).deletingPathExtension
        } else {
            subject = nil
        }

        let body = bodyParts.isEmpty ? nil : bodyParts.joined(separator: "\n\n")

        guard subject != nil || body != nil || !files.isEmpty else {
            state.phase = .failed(warnings.first ?? "mxr could not read the shared item.")
            return
        }

        do {
            let staged = try MXSharedCompose.stage(
                subject: subject,
                body: body,
                files: files,
                warnings: warnings
            )
            guard let url = URL(string: "mxr://share/\(staged.id)") else {
                state.phase = .failed("Could not open mxr.")
                return
            }
            handoffURL = url
            state.summary = buildSummary(fileCount: staged.attachments.count, hasText: body != nil)
            state.phase = .ready
            triggerOpen()
        } catch {
            state.phase = .failed("Could not prepare the shared item. \(error.localizedDescription)")
        }
    }

    private func buildSummary(fileCount: Int, hasText: Bool) -> String {
        if fileCount > 0 && hasText {
            let label = fileCount == 1 ? "1 attachment" : "\(fileCount) attachments"
            return "Ready with text and \(label)."
        }
        if fileCount > 0 {
            return fileCount == 1 ? "1 attachment ready." : "\(fileCount) attachments ready."
        }
        return "Message draft ready."
    }

    private func triggerOpen() {
        guard let url = handoffURL else { return }
        if !openHostApp(url: url, completion: { [weak self] opened in
            self?.handleOpenResult(opened)
        }) {
            extensionContext?.open(url, completionHandler: Self.makeOpenCompletion(for: self))
        }
    }

    private func handleOpenResult(_ opened: Bool) {
        if opened {
            extensionContext?.completeRequest(returningItems: nil)
        } else {
            state.summary = "Tap Open in mxr to finish."
        }
    }

    nonisolated private static func makeOpenCompletion(for controller: ShareViewController) -> @Sendable (Bool) -> Void {
        { [weak controller] opened in
            Task { @MainActor in
                controller?.handleOpenResult(opened)
            }
        }
    }

    private func openHostApp(url: URL, completion: @escaping @MainActor (Bool) -> Void) -> Bool {
        var responder: UIResponder? = self
        while let current = responder {
            if let application = current as? UIApplication {
                application.open(url, options: [:]) { opened in
                    Task { @MainActor in
                        completion(opened)
                    }
                }
                return true
            }
            responder = current.next
        }
        return false
    }

    private func cancelShare() {
        extensionContext?.cancelRequest(withError: NSError(domain: "xyz.planetaryescape.Mxr.ShareExtension", code: 0))
    }
}

@MainActor
@Observable
private final class ShareViewState {
    enum Phase: Equatable {
        case preparing
        case ready
        case failed(String)
    }

    var phase: Phase = .preparing
    var summary: String = "Preparing your message..."
}

private struct ShareHandoffView: View {
    let state: ShareViewState
    let onOpen: () -> Void
    let onCancel: () -> Void

    var body: some View {
        ZStack {
            Color.black.opacity(0.35).ignoresSafeArea()
            VStack(alignment: .leading, spacing: 14) {
                HStack {
                    Text("mxr")
                        .font(.headline.weight(.semibold))
                    Spacer()
                    Button("Cancel", action: onCancel)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }

                switch state.phase {
                case .preparing:
                    HStack(spacing: 10) {
                        ProgressView()
                        Text(state.summary)
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }
                case .ready:
                    Text(state.summary)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                    Button(action: onOpen) {
                        Text("Open in mxr")
                            .font(.subheadline.weight(.semibold))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 10)
                    }
                    .buttonStyle(.borderedProminent)
                case .failed(let message):
                    Text(message)
                        .font(.subheadline)
                        .foregroundStyle(.red)
                    Button("Close", action: onCancel)
                        .frame(maxWidth: .infinity)
                        .buttonStyle(.bordered)
                }
            }
            .padding(20)
            .frame(maxWidth: 320)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .padding(24)
        }
    }
}

private enum ExtractedShareItem: Sendable {
    case file(MXSharedCompose.InputFile)
    case webURL(URL)
    case text(String)
    case warning(String)
    case empty
}

private final class UncheckedProviderBox: @unchecked Sendable {
    let provider: NSItemProvider

    init(_ provider: NSItemProvider) {
        self.provider = provider
    }
}

private enum ShareItemExtractor {
    static func extract(from box: UncheckedProviderBox, fallbackIndex: Int) async -> ExtractedShareItem {
        let provider = box.provider
        let suggested = provider.suggestedName

        if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
            if let fileURL = await loadURL(from: provider, typeIdentifier: UTType.fileURL.identifier),
               fileURL.isFileURL {
                return readFileURL(fileURL, suggestedName: suggested, contentType: nil)
            }
        }

        if provider.hasItemConformingToTypeIdentifier(UTType.pdf.identifier) {
            return await loadFileRepresentation(from: provider, type: .pdf, suggestedName: suggested, fallbackBase: "Document-\(fallbackIndex)")
        }

        if provider.hasItemConformingToTypeIdentifier(UTType.movie.identifier) {
            return await loadFileRepresentation(from: provider, type: .movie, suggestedName: suggested, fallbackBase: "Video-\(fallbackIndex)")
        }

        if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) {
            let result = await loadFileRepresentation(from: provider, type: .image, suggestedName: suggested, fallbackBase: "Photo-\(fallbackIndex)")
            if case .file = result {
                return result
            }
            if let image = await loadImage(from: provider) {
                if let jpeg = image.jpegData(compressionQuality: 0.9) {
                    let name = MXSharedCompose.sanitizeFilename((suggested ?? "Photo-\(fallbackIndex)") + ".jpg", fallbackExtension: "jpg")
                    return .file(MXSharedCompose.InputFile(filename: name, mimeType: "image/jpeg", data: jpeg))
                }
            }
            return result
        }

        if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier) {
            if let url = await loadURL(from: provider, typeIdentifier: UTType.url.identifier) {
                if url.isFileURL {
                    return readFileURL(url, suggestedName: suggested, contentType: nil)
                }
                return .webURL(url)
            }
        }

        if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier) {
            if let text = await loadString(from: provider, typeIdentifier: UTType.plainText.identifier) {
                return .text(text)
            }
        }

        if let firstTypeID = provider.registeredTypeIdentifiers.first,
           let utType = UTType(firstTypeID),
           utType.conforms(to: .data) {
            return await loadFileRepresentation(from: provider, type: utType, suggestedName: suggested, fallbackBase: "Attachment-\(fallbackIndex)")
        }

        return .empty
    }

    private static func readFileURL(_ url: URL, suggestedName: String?, contentType: UTType?) -> ExtractedShareItem {
        let accessed = url.startAccessingSecurityScopedResource()
        defer { if accessed { url.stopAccessingSecurityScopedResource() } }
        let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentTypeKey])
        let resolvedType = contentType ?? values?.contentType
        let rawName = url.lastPathComponent.isEmpty ? (suggestedName ?? "attachment") : url.lastPathComponent
        let name = MXSharedCompose.sanitizeFilename(rawName, fallbackExtension: resolvedType?.preferredFilenameExtension)
        if let size = values?.fileSize, size > MXSharedCompose.maxAttachmentBytes {
            return .warning("\(name) is larger than 25 MB and was skipped.")
        }
        guard let data = try? Data(contentsOf: url), !data.isEmpty else {
            return .warning("Could not read \(name).")
        }
        if data.count > MXSharedCompose.maxAttachmentBytes {
            return .warning("\(name) is larger than 25 MB and was skipped.")
        }
        let mime = MXSharedCompose.mimeType(forFilename: name, contentType: resolvedType)
        return .file(MXSharedCompose.InputFile(filename: name, mimeType: mime, data: data))
    }

    private static func loadFileRepresentation(
        from provider: NSItemProvider,
        type: UTType,
        suggestedName: String?,
        fallbackBase: String
    ) async -> ExtractedShareItem {
        await withCheckedContinuation { continuation in
            provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { url, error in
                guard let url, error == nil else {
                    let label = suggestedName ?? fallbackBase
                    continuation.resume(returning: .warning("Could not read \(label)."))
                    return
                }
                let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentTypeKey])
                let resolvedType = values?.contentType ?? type
                let ext = url.pathExtension.isEmpty ? (resolvedType.preferredFilenameExtension ?? "") : url.pathExtension
                let baseName: String
                if !url.lastPathComponent.isEmpty && url.lastPathComponent != "data" {
                    baseName = url.lastPathComponent
                } else if let suggestedName, !suggestedName.isEmpty {
                    baseName = ext.isEmpty || (suggestedName as NSString).pathExtension != "" ? suggestedName : "\(suggestedName).\(ext)"
                } else {
                    baseName = ext.isEmpty ? fallbackBase : "\(fallbackBase).\(ext)"
                }
                let safeName = MXSharedCompose.sanitizeFilename(baseName, fallbackExtension: ext.isEmpty ? nil : ext)
                if let size = values?.fileSize, size > MXSharedCompose.maxAttachmentBytes {
                    continuation.resume(returning: .warning("\(safeName) is larger than 25 MB and was skipped."))
                    return
                }
                guard let data = try? Data(contentsOf: url), !data.isEmpty else {
                    continuation.resume(returning: .warning("Could not read \(safeName)."))
                    return
                }
                if data.count > MXSharedCompose.maxAttachmentBytes {
                    continuation.resume(returning: .warning("\(safeName) is larger than 25 MB and was skipped."))
                    return
                }
                let mime = MXSharedCompose.mimeType(forFilename: safeName, contentType: resolvedType)
                continuation.resume(returning: .file(MXSharedCompose.InputFile(filename: safeName, mimeType: mime, data: data)))
            }
        }
    }

    private static func loadURL(from provider: NSItemProvider, typeIdentifier: String) async -> URL? {
        await withCheckedContinuation { continuation in
            provider.loadItem(forTypeIdentifier: typeIdentifier, options: nil) { item, _ in
                if let url = item as? URL {
                    continuation.resume(returning: url)
                } else if let data = item as? Data, let text = String(data: data, encoding: .utf8), let url = URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines)) {
                    continuation.resume(returning: url)
                } else if let text = item as? String, let url = URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines)) {
                    continuation.resume(returning: url)
                } else {
                    continuation.resume(returning: nil)
                }
            }
        }
    }

    private static func loadString(from provider: NSItemProvider, typeIdentifier: String) async -> String? {
        await withCheckedContinuation { continuation in
            provider.loadItem(forTypeIdentifier: typeIdentifier, options: nil) { item, _ in
                if let text = item as? String {
                    continuation.resume(returning: text)
                } else if let data = item as? Data, let text = String(data: data, encoding: .utf8) {
                    continuation.resume(returning: text)
                } else {
                    continuation.resume(returning: nil)
                }
            }
        }
    }

    private static func loadImage(from provider: NSItemProvider) async -> UIImage? {
        await withCheckedContinuation { continuation in
            provider.loadItem(forTypeIdentifier: UTType.image.identifier, options: nil) { item, _ in
                if let image = item as? UIImage {
                    continuation.resume(returning: image)
                } else if let url = item as? URL, let data = try? Data(contentsOf: url), let image = UIImage(data: data) {
                    continuation.resume(returning: image)
                } else if let data = item as? Data, let image = UIImage(data: data) {
                    continuation.resume(returning: image)
                } else {
                    continuation.resume(returning: nil)
                }
            }
        }
    }
}
