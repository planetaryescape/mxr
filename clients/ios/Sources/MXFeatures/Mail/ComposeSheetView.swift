import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

public struct ComposeSheetView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize

    private let trigger: ComposeTrigger

    @State private var model: ComposeModel
    @State private var showsCc = false
    @State private var showsBcc = false
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var showsPhotoPicker = false
    @State private var showsFileImporter = false
    @State private var showsCamera = false
    @State private var proof: ComposeProof?
    @State private var showsSendLater = false
    @State private var showsDiscardConfirm = false
    @State private var isSending = false
    @State private var sendError: String?
    @State private var showsDraftRecipients = false
    @State private var didFinish = false
    @FocusState private var focus: ComposeField?

    public init(trigger: ComposeTrigger) {
        self.trigger = trigger
        _model = State(initialValue: trigger.inlineReply?.model ?? ComposeModel())
    }

    private var navigationTitle: String {
        switch model.kind {
        case "reply": "Reply"
        case "reply_all": "Reply all"
        case "forward": "Forward"
        default: "New message"
        }
    }

    public var body: some View {
        composeWithPickers
            .modifier(ReplyRecipientReview(model: model))
            .alert("Check who gets this reply", isPresented: $showsDraftRecipients) {
                Button("Edit recipients") { focus = .to }
                Button("Keep draft recipients") { focus = .body }
                Button("Cancel", role: .cancel) { dismiss() }
            } message: {
                Text(model.replyAudienceChange(for: trigger.kind) ?? "")
            }
            .onChange(of: model.cc.isEmpty) { _, empty in
                if !empty { showsCc = true }
            }
            .sheet(item: $proof) { item in
                proofSheet(item)
            }
            .sheet(isPresented: $showsSendLater) {
                SnoozeScheduleSheet(title: "When should this send?", actionLabel: "Send later") { date, _ in
                    Task {
                        try? await Task.sleep(for: .milliseconds(400))
                        await beginSend(sendAt: date, doneHere: false)
                    }
                }
            }
            .confirmationDialog(
                model.serverDraftChanged ? "Discard the phone copy?" : "Discard this draft?",
                isPresented: $showsDiscardConfirm,
                titleVisibility: .visible
            ) {
                Button(discardTitle, role: .destructive) {
                    Task {
                        await model.discard()
                        didFinish = true
                        let message = model.serverDraftChanged ? "Phone copy discarded" : "Draft discarded"
                        store.showToast(UndoToastState(message: message, glyphName: MXGlyph.trash.systemName, canUndo: false))
                        dismiss()
                    }
                }
                Button("Keep writing", role: .cancel) {}
            } message: {
                Text(model.serverDraftChanged ? "You’ll lose the edits on this phone. The server draft stays in Drafts." : "It cannot be brought back.")
            }
    }

    private var discardTitle: String { model.serverDraftChanged ? "Discard phone copy" : "Discard draft" }

    private var composeWithPickers: some View {
        composeWithAutosave
            .photosPicker(
                isPresented: $showsPhotoPicker,
                selection: $photoItems,
                maxSelectionCount: 10,
                matching: .any(of: [.images, .videos])
            )
            .fileImporter(isPresented: $showsFileImporter, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
                Task { await importFiles(result) }
            }
            .sheet(isPresented: $showsCamera) {
                ComposeCameraPicker { image in
                    showsCamera = false
                    guard let image else { return }
                    attachCapturedPhoto(image)
                }
                .ignoresSafeArea()
            }
    }

    private var composeWithAutosave: some View {
        composeShell
            .onChange(of: model.to) { _, _ in model.scheduleSave() }
            .onChange(of: model.cc) { _, _ in model.scheduleSave() }
            .onChange(of: model.bcc) { _, _ in model.scheduleSave() }
            .onChange(of: model.subject) { _, _ in model.scheduleSave() }
            .onChange(of: model.body) { _, _ in
                model.scheduleSave()
                if sendError != nil { sendError = nil }
            }
            .onChange(of: model.accountID) { _, _ in model.scheduleSave() }
            .onChange(of: photoItems) { _, items in
                guard !items.isEmpty else { return }
                Task { await importPhotos(items) }
            }
            .onDisappear { closeOut() }
    }

    private var composeShell: some View {
        NavigationStack {
            ScrollView {
                composeFormContent
                    .disabled(!model.hasStarted || model.isStarting)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(theme.inkDesk.ignoresSafeArea())
            .safeAreaInset(edge: .bottom, spacing: 0) { bottomBar }
            .mxInlineTitle(navigationTitle)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                        .foregroundStyle(theme.text2)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Button(role: .destructive) {
                            showsDiscardConfirm = true
                        } label: {
                            Label(discardTitle, systemImage: MXGlyph.trash.systemName)
                        }
                    } label: {
                        MXIcon(.more, size: .toolbar)
                            .foregroundStyle(theme.text2)
                            .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                    }
                    .accessibilityLabel("More")
                    .accessibilityIdentifier("compose.more")
                }
            }
        }
        .presentationDetents([.large])
        .presentationBackground(theme.inkDesk)
        .interactiveDismissDisabled(isSending)
        .task {
            await model.start(trigger: trigger, store: store)
            if !trigger.initialWarnings.isEmpty {
                sendError = trigger.initialWarnings.joined(separator: " ")
            }
            if model.replyAudienceChange(for: trigger.kind) != nil {
                showsDraftRecipients = true
            } else if model.to.isEmpty {
                focus = .to
            } else {
                focus = .body
            }
        }
    }

    private var composeFormContent: some View {
        let hasCc = showsCc || !model.cc.isEmpty
        let hasBcc = showsBcc || !model.bcc.isEmpty
        return VStack(alignment: .leading, spacing: 0) {
            if store.accounts.count > 1 {
                fromRow
                MXHairline()
            }
            ComposeRecipientRow(
                label: "To", addresses: $model.to, input: $model.pendingTo, focus: $focus,
                field: .to, next: hasCc ? .cc : hasBcc ? .bcc : .subject
            ) {
                HStack(spacing: 0) {
                    if !hasCc {
                        Button("Cc") { showsCc = true; focus = .cc }
                            .buttonStyle(MXQuietButtonStyle(tone: .secondary))
                    }
                    if !hasBcc {
                        Button("Bcc") { showsBcc = true; focus = .bcc }
                            .buttonStyle(MXQuietButtonStyle(tone: .secondary))
                    }
                }
            }
            MXHairline()
            if hasCc {
                ComposeRecipientRow(
                    label: "Cc", addresses: $model.cc, input: $model.pendingCc, focus: $focus,
                    field: .cc, next: hasBcc ? .bcc : .subject
                ) { EmptyView() }
                MXHairline()
            }
            if hasBcc {
                ComposeRecipientRow(
                    label: "Bcc", addresses: $model.bcc, input: $model.pendingBcc, focus: $focus,
                    field: .bcc, next: .subject
                ) { EmptyView() }
                MXHairline()
            }
            TextField("Subject", text: $model.subject)
                .mxFont(.heading)
                .foregroundStyle(theme.text1)
                .focused($focus, equals: .subject)
                .submitLabel(.next)
                .onSubmit { focus = .body }
                .padding(.horizontal, MXSpace.pageX)
                .frame(minHeight: MXHit.min)
            MXHairline(strong: true)
            bodyEditor
            if !model.attachments.isEmpty {
                attachmentRows
            }
        }
    }

    private var fromRow: some View {
        Menu {
            ForEach(store.accounts) { account in
                Button {
                    model.accountID = account.id
                    model.fromAddress = account.email
                } label: {
                    if account.id == model.accountID {
                        Label("\(account.name) · \(account.email)", systemImage: MXGlyph.check.systemName)
                    } else {
                        Text("\(account.name) · \(account.email)")
                    }
                }
            }
        } label: {
            HStack(spacing: MXSpace.s) {
                Text("From")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .frame(minWidth: 40, alignment: .leading)
                if let account = store.account(for: model.accountID) {
                    MXAccountMark(tag: account.shortTag, slot: store.accountSlot(for: account.id))
                    Text("\(account.name) · \(model.fromAddress ?? account.email)")
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                        .truncationMode(.middle)
                } else {
                    Text(model.fromAddress ?? "Choose an account")
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                }
                Spacer(minLength: MXSpace.s)
                MXIcon(.chevronDown, size: .meta)
                    .foregroundStyle(theme.text3)
            }
            .padding(.horizontal, MXSpace.pageX)
            .frame(minHeight: MXHit.min)
            .contentShape(Rectangle())
        }
        .accessibilityLabel("From \(model.fromAddress ?? "")")
    }

    private var bodyEditor: some View {
        ZStack(alignment: .topLeading) {
            if model.body.isEmpty {
                Text("Write your message.")
                    .mxFont(.reading)
                    .foregroundStyle(theme.text3)
                    .padding(.top, 8)
                    .padding(.leading, 5)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
            TextEditor(text: $model.body)
                .mxFont(.reading)
                .foregroundStyle(theme.text1)
                .scrollContentBackground(.hidden)
                .scrollDisabled(true)
                .focused($focus, equals: .body)
                .frame(minHeight: 260)
                .accessibilityLabel("Message")
        }
        .padding(.horizontal, MXSpace.pageX - 5)
        .padding(.top, MXSpace.s)
    }

    private var attachmentRows: some View {
        VStack(alignment: .leading, spacing: 0) {
            MXHairline()
            ForEach(model.attachments) { attachment in
                attachmentRow(attachment)
                MXHairline()
                    .padding(.leading, MXSpace.pageX)
            }
        }
    }

    private func attachmentRow(_ attachment: ComposeAttachment) -> some View {
        HStack(spacing: MXSpace.m) {
            Group {
                if attachment.isUploading {
                    ProgressView()
                        .controlSize(.small)
                        .tint(theme.text3)
                } else if attachment.failure != nil {
                    MXIcon(.warning, size: .row)
                        .foregroundStyle(theme.danger)
                } else {
                    MXIcon(.attachment, size: .row)
                        .foregroundStyle(theme.text3)
                }
            }
            .frame(width: 20)
            VStack(alignment: .leading, spacing: 2) {
                Text(attachment.name)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text(attachmentDetail(attachment))
                    .mxFont(.meta)
                    .foregroundStyle(attachment.failure != nil ? theme.danger : theme.text3)
                    .lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: MXSpace.s)
            if attachment.failure != nil {
                Button {
                    sendError = nil
                    model.retryAttachment(attachment.id)
                } label: {
                    MXIcon(.retry, size: .meta)
                        .foregroundStyle(theme.signal)
                        .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(isSending)
                .accessibilityLabel("Retry \(attachment.name)")
            }
            Button {
                sendError = nil
                model.removeAttachment(attachment.id)
            } label: {
                MXIcon(.close, size: .meta)
                    .foregroundStyle(theme.text3)
                    .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(isSending)
            .accessibilityLabel("Remove \(attachment.name)")
        }
        .padding(.leading, MXSpace.pageX)
        .padding(.vertical, MXSpace.xs)
        .frame(minHeight: MXHit.min)
        .accessibilityElement(children: .contain)
    }

    private func attachmentDetail(_ attachment: ComposeAttachment) -> String {
        switch attachment.state {
        case .uploading:
            return "\(MailText.bytes(attachment.size)) · Uploading"
        case .uploaded(_, let sizeBytes):
            return sizeBytes > 0 ? MailText.bytes(sizeBytes) : "Attached"
        case .failed(let reason):
            return "Did not upload. \(reason)"
        }
    }

    private var statusLine: String? {
        if let sendError { return sendError }
        let uploading = model.uploadingCount
        if uploading > 0 {
            return "Uploading \(MailText.plural(uploading, "attachment")). Send unlocks when it finishes."
        }
        if let saveError = model.saveError { return saveError }
        if model.hasStarted && !model.isStarting && !store.isSampleMode && !model.isServerBacked && !model.isEmpty {
            return "Saved on this phone. Not on the server yet."
        }
        return nil
    }

    private var bottomBar: some View {
        VStack(spacing: 0) {
            MXHairline(strong: true)
            if let statusLine {
                Text(statusLine)
                    .mxFont(.meta)
                    .foregroundStyle(sendError != nil ? theme.danger : theme.text3)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.top, MXSpace.s)
            }
            HStack(spacing: MXSpace.s) {
                Menu {
                    Button {
                        showsFileImporter = true
                    } label: {
                        Label("Choose files", systemImage: MXGlyph.folder.systemName)
                    }
                    Button {
                        showsPhotoPicker = true
                    } label: {
                        Label("Photo & video library", systemImage: "photo.on.rectangle")
                    }
                    if UIImagePickerController.isSourceTypeAvailable(.camera) {
                        Button {
                            showsCamera = true
                        } label: {
                            Label("Take photo", systemImage: "camera")
                        }
                    }
                } label: {
                    HStack(spacing: MXSpace.xs) {
                        MXIcon(.attachment, size: .row)
                        Text(model.attachments.isEmpty ? "Attach" : "Attach (\(model.attachments.count))")
                            .mxFont(.bodyStrong)
                    }
                    .foregroundStyle(theme.text1)
                    .padding(.horizontal, MXSpace.m)
                    .frame(minHeight: MXHit.min)
                    .overlay(
                        RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous)
                            .strokeBorder(theme.rule, lineWidth: 1)
                    )
                    .contentShape(Rectangle())
                }
                .accessibilityLabel("Attach")
                Spacer()
                sendButton
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.s)
        }
        .background(theme.inkLamp)
    }

    private var sendButton: some View {
        Menu {
            Button {
                showsSendLater = true
            } label: {
                Label("Send later", systemImage: MXGlyph.calendar.systemName)
            }
            if model.threadID != nil {
                Button {
                    Task { await beginSend(sendAt: nil, doneHere: true) }
                } label: {
                    Label("Send and done here", systemImage: MXGlyph.doneHere.systemName)
                }
            }
        } label: {
            HStack(spacing: MXSpace.s) {
                if isSending {
                    ProgressView().tint(theme.text2)
                } else {
                    MXIcon(.send, size: .row)
                }
                Text("Send")
            }
        } primaryAction: {
            Task { await beginSend(sendAt: nil, doneHere: false) }
        }
        .menuStyle(.button)
        .buttonStyle(.mxPrimary)
        .disabled(isSending || model.isStarting || model.uploadingCount > 0 || !model.hasAnyRecipient)
        .accessibilityLabel("Send")
        .accessibilityIdentifier("compose.send")
        .accessibilityHint("Long press for Send later")
    }

    @ViewBuilder
    private func proofSheet(_ item: ComposeProof) -> some View {
        switch item.kind {
        case .safety(let report):
            MXProofSheet(
                title: "Check before sending",
                explanation: "Safety Check found \(MailText.plural(report.warnings.count, "thing")) to look at.",
                items: report.warnings.map { warning in
                    MXProofItem(id: warning.id, primary: MailText.safetyKind(warning.kind), secondary: warning.message)
                },
                applyTitle: item.pending.sendAt == nil ? "Send anyway" : "Send now anyway",
                isApplying: isSending,
                collapsedCount: 6,
                onApply: {
                    let pending = PendingSend(sendAt: nil, doneHere: item.pending.doneHere)
                    Task { await deliver(pending, overrideToken: report.override_safety_token) }
                },
                onCancel: { proof = nil }
            )
        }
    }

    private func beginSend(sendAt: Date?, doneHere: Bool) async {
        guard !isSending else { return }
        MXHaptics.shared.sendPressed()
        sendError = nil
        model.commitRecipients()
        let recipients = model.allRecipients
        guard !recipients.isEmpty else {
            sendError = "Add at least one recipient."
            focus = .to
            return
        }
        if let bad = recipients.first(where: { !ComposeAddress.isValid($0) }) {
            sendError = "\(bad) is not a valid address."
            return
        }
        if model.uploadingCount > 0 {
            sendError = "Wait for the attachments to finish uploading."
            return
        }
        if let failed = model.failedAttachments.first {
            sendError = "\(failed.name) did not upload. Retry it or remove it."
            return
        }
        await continueSend(PendingSend(sendAt: sendAt, doneHere: doneHere))
    }

    private func continueSend(_ pending: PendingSend) async {
        if store.isSampleMode {
            didFinish = true
            await model.discard()
            store.showToast(UndoToastState(message: "Sample mail: nothing was sent.", glyphName: MXGlyph.send.systemName, canUndo: false))
            dismiss()
            return
        }
        isSending = true
        defer { isSending = false }
        do {
            let report = try await model.safetyCheck()
            if report.blocked {
                throw ComposeError.blocked(report.warnings.map(\.message))
            }
            if !report.warnings.isEmpty {
                proof = ComposeProof(kind: .safety(report), pending: pending)
                return
            }
        } catch {
            MXHaptics.shared.failure()
            sendError = error.localizedDescription
            return
        }
        await deliver(pending, overrideToken: nil)
    }

    private func deliver(_ pending: PendingSend, overrideToken: String?) async {
        isSending = true
        defer { isSending = false }
        do {
            try await model.deliver(overrideToken: overrideToken, sendAt: pending.sendAt, doneHere: pending.doneHere)
            proof = nil
            didFinish = true
            dismiss()
        } catch {
            proof = nil
            MXHaptics.shared.failure()
            sendError = error.localizedDescription
        }
    }

    private func closeOut() {
        guard !didFinish else {
            trigger.inlineReply?.returnFromComposer(nil)
            return
        }
        model.commitRecipients()
        let model = model
        let isFreshEmpty = model.isEmpty && trigger.draftID == nil
        trigger.inlineReply?.returnFromComposer(isFreshEmpty ? nil : model)
        let store = store
        Task {
            guard let profile = model.profile, profile.store === store else { return }
            if isFreshEmpty {
                await model.discard()
            } else {
                await model.saveNow()
                guard profile.store != nil else { return }
                if model.threadID != nil { store.savedReplyRevision &+= 1 }
                if !store.isSampleMode, let drafts = try? await profile.api.fetchDrafts(), profile.store != nil {
                    store.drafts = drafts
                }
            }
        }
    }

    private func attachCapturedPhoto(_ image: UIImage) {
        guard let data = image.jpegData(compressionQuality: 0.88) else {
            reportImportProblems(["Could not read the captured photo."])
            return
        }
        let name = "Photo \(model.attachments.count + 1).jpg"
        if let problem = model.addAttachment(name: name, mimeType: "image/jpeg", data: data) {
            reportImportProblems([problem])
        }
    }

    private func importPhotos(_ items: [PhotosPickerItem]) async {
        photoItems = []
        var problems: [String] = []
        for item in items {
            let contentType = item.supportedContentTypes.first
            var loadedData: Data?
            var loadedExt = contentType?.preferredFilenameExtension
            var loadedName: String?

            do {
                if let file = try await item.loadTransferable(type: ImportedMediaFile.self) {
                    if let tooLargeBytes = file.tooLargeBytes {
                        let label = file.filename ?? "Selected item"
                        problems.append("\(label) is \(MailText.bytes(tooLargeBytes)). Attachments must be 25 MB or smaller.")
                        continue
                    }
                    if let url = file.url {
                        defer { try? FileManager.default.removeItem(at: url) }
                        let values = try? url.resourceValues(forKeys: [.fileSizeKey])
                        if let size = values?.fileSize, size > MxrAPIClient.maxAttachmentBytes {
                            let label = file.filename ?? url.lastPathComponent
                            problems.append("\(label) is \(MailText.bytes(UInt64(size))). Attachments must be 25 MB or smaller.")
                            continue
                        }
                        if let fileData = try? Data(contentsOf: url), !fileData.isEmpty {
                            loadedData = fileData
                            if !url.pathExtension.isEmpty {
                                loadedExt = url.pathExtension
                            }
                            if let name = file.filename, !name.isEmpty {
                                loadedName = name
                            }
                        }
                    }
                }
            } catch {}

            if loadedData == nil {
                do {
                    if let raw = try await item.loadTransferable(type: Data.self), !raw.isEmpty {
                        loadedData = raw
                    }
                } catch {
                    problems.append("An item could not be read. \(error.localizedDescription)")
                    continue
                }
            }

            guard let data = loadedData else {
                problems.append("A photo or video could not be read.")
                continue
            }

            let isMovie = contentType?.conforms(to: .movie) == true
            let ext = loadedExt ?? (isMovie ? "mov" : "jpg")
            let fallbackPrefix = isMovie ? "Video" : "Photo"
            let name = loadedName ?? "\(fallbackPrefix) \(model.attachments.count + 1).\(ext)"
            let mime = ComposeAttachment.mimeType(forFilename: name, contentType: contentType)
            if let problem = model.addAttachment(name: name, mimeType: mime, data: data) {
                problems.append(problem)
            }
        }
        reportImportProblems(problems)
    }

    private func importFiles(_ result: Result<[URL], Error>) async {
        switch result {
        case .success(let urls):
            var problems: [String] = []
            for url in urls {
                let name = url.lastPathComponent
                switch await ComposeFileReader.read(url) {
                case .loaded(let data, let contentType):
                    let mime = ComposeAttachment.mimeType(forFilename: name, contentType: contentType)
                    if let problem = model.addAttachment(name: name, mimeType: mime, data: data) {
                        problems.append(problem)
                    }
                case .tooLarge(let size):
                    problems.append("\(name) is \(MailText.bytes(size)). Attachments must be 25 MB or smaller.")
                case .unreadable(let reason):
                    problems.append("Could not read \(name). \(reason)")
                }
            }
            reportImportProblems(problems)
        case .failure(let error):
            sendError = "Could not attach that file. \(error.localizedDescription)"
        }
    }

    private func reportImportProblems(_ problems: [String]) {
        guard !problems.isEmpty else { return }
        MXHaptics.shared.failure()
        sendError = problems.joined(separator: " ")
    }
}

enum ComposeFileReader {
    enum Outcome: Sendable {
        case loaded(Data, UTType?)
        case tooLarge(UInt64)
        case unreadable(String)
    }

    static func read(_ url: URL) async -> Outcome {
        await Task.detached(priority: .userInitiated) {
            let accessed = url.startAccessingSecurityScopedResource()
            defer { if accessed { url.stopAccessingSecurityScopedResource() } }
            let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentTypeKey])
            if let size = values?.fileSize, size > MxrAPIClient.maxAttachmentBytes {
                return Outcome.tooLarge(UInt64(size))
            }
            do {
                let data = try Data(contentsOf: url)
                if data.count > MxrAPIClient.maxAttachmentBytes {
                    return Outcome.tooLarge(UInt64(data.count))
                }
                return Outcome.loaded(data, values?.contentType)
            } catch {
                return Outcome.unreadable(error.localizedDescription)
            }
        }.value
    }
}

enum ComposeField: Hashable {
    case to
    case cc
    case bcc
    case subject
    case body
}

struct PendingSend {
    let sendAt: Date?
    let doneHere: Bool
}

struct ComposeProof: Identifiable {
    enum Kind {
        case safety(MxrSafetyReport)
    }

    let id = UUID()
    let kind: Kind
    let pending: PendingSend
}

struct ComposeRecipientRow<Accessory: View>: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize

    let label: String
    @Binding var addresses: [String]
    @Binding var input: String
    var focus: FocusState<ComposeField?>.Binding
    let field: ComposeField
    let next: ComposeField
    @ViewBuilder let accessory: () -> Accessory

    @State private var suggestions: [MxrContactSuggestion] = []

    init(
        label: String,
        addresses: Binding<[String]>,
        input: Binding<String>,
        focus: FocusState<ComposeField?>.Binding,
        field: ComposeField,
        next: ComposeField,
        @ViewBuilder accessory: @escaping () -> Accessory
    ) {
        self.label = label
        self._addresses = addresses
        self._input = input
        self.next = next
        self.focus = focus
        self.field = field
        self.accessory = accessory
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            let layout = typeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: MXSpace.xs))
                : AnyLayout(HStackLayout(alignment: .top, spacing: MXSpace.s))
            layout {
                Text(label)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .frame(minWidth: 40, minHeight: typeSize.isAccessibilitySize ? nil : MXHit.min, alignment: .leading)
                recipients
                accessory()
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.xxs)

            if !suggestions.isEmpty && focus.wrappedValue == field {
                VStack(spacing: 0) {
                    ForEach(suggestions.prefix(5)) { suggestion in
                        Button {
                            add(suggestion.name.map { "\($0) <\(suggestion.email)>" } ?? suggestion.email)
                        } label: {
                            HStack(spacing: MXSpace.m) {
                                MXAvatar(name: suggestion.name ?? suggestion.email, size: 28)
                                VStack(alignment: .leading, spacing: 0) {
                                    Text(suggestion.name ?? suggestion.email)
                                        .mxFont(.body)
                                        .foregroundStyle(theme.text1)
                                        .lineLimit(1)
                                    if suggestion.name != nil {
                                        Text(suggestion.email)
                                            .mxFont(.meta)
                                            .foregroundStyle(theme.text3)
                                            .lineLimit(1)
                                    }
                                }
                                Spacer()
                            }
                            .padding(.horizontal, MXSpace.pageX)
                            .frame(minHeight: MXHit.min)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.mxRow)
                    }
                }
                .background(theme.inkOverlay)
            }
        }
        .task(id: input) {
            await lookUp(input)
        }
        .onChange(of: focus.wrappedValue) { _, newValue in
            if newValue != field, !input.trimmingCharacters(in: .whitespaces).isEmpty {
                commit()
            }
        }
    }

    private var recipients: some View {
        let collapsed = !addresses.isEmpty && input.isEmpty && focus.wrappedValue != field && addresses.allSatisfy(ComposeAddress.isValid)
        return MailFlowLayout {
            if !collapsed {
                ForEach(Array(addresses.enumerated()), id: \.offset) { offset, address in
                    chip(address, at: offset)
                }
            }
            ZStack(alignment: .leading) {
                TextField(addresses.isEmpty ? "Type a name or address" : "", text: $input)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .keyboardType(.emailAddress)
                    .textContentType(.emailAddress)
                    .submitLabel(.next)
                    .focused(focus, equals: field)
                    .frame(minHeight: MXHit.min)
                    .accessibilityLabel(label)
                    .onSubmit {
                        commit()
                        focus.wrappedValue = next
                    }
                    .onChange(of: input) { _, value in
                        if let last = value.last, last == "," || last == ";" || (last == " " && value.contains("@")) {
                            commit()
                        }
                    }
                    .onKeyPress(.delete) {
                        guard input.isEmpty, !addresses.isEmpty else { return .ignored }
                        addresses.removeLast()
                        return .handled
                    }
                    .accessibilityIdentifier("compose.recipient.\(label)")
                    .accessibilityHidden(collapsed)
                if collapsed { addressSummary }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var addressSummary: some View {
        Button {
            focus.wrappedValue = field
        } label: {
            HStack(spacing: MXSpace.s) {
                if let first = addresses.first {
                    MXAvatar(name: displayName(first), size: MXSize.countHeight)
                }
                Text(addresses.map(displayName).joined(separator: ", "))
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, minHeight: MXHit.min, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Edit \(label)")
        .accessibilityValue(addresses.joined(separator: ", "))
    }

    private func chip(_ address: String, at offset: Int) -> some View {
        let valid = ComposeAddress.isValid(address)
        let display = displayName(address)
        return HStack(spacing: MXSpace.xs) {
            MXAvatar(name: display, size: MXSize.countHeight)
            Text(display)
                .mxFont(.control)
                .foregroundStyle(valid ? theme.text1 : theme.danger)
                .lineLimit(1)
            Button {
                addresses.remove(at: offset)
            } label: {
                MXIcon(.close, size: .meta)
                    .foregroundStyle(theme.text3)
                    .frame(width: MXHit.min, height: MXHit.min)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Remove \(display)")
        }
        .padding(.leading, MXSpace.s)
        .padding(.trailing, MXSpace.xxs)
        .frame(minHeight: MXSize.chipHeight)
        .background(theme.inkLamp, in: Capsule())
        .overlay {
            if !valid { Capsule().strokeBorder(theme.danger, lineWidth: 1) }
        }
        .frame(minHeight: MXHit.min)
        .accessibilityElement(children: .combine)
        .accessibilityValue(valid ? "" : "Not a valid address")
    }

    private func displayName(_ address: String) -> String {
        let trimmed = address.trimmingCharacters(in: .whitespaces)
        if let open = trimmed.lastIndex(of: "<"), open > trimmed.startIndex {
            let name = trimmed[..<open].trimmingCharacters(in: CharacterSet(charactersIn: " \""))
            if !name.isEmpty { return name }
        }
        return ComposeAddress.bare(trimmed)
    }

    private func commit() {
        ComposeAddress.commit(&input, into: &addresses)
        suggestions = []
    }

    private func add(_ address: String) {
        input = address
        commit()
    }

    private func lookUp(_ text: String) async {
        let query = text.trimmingCharacters(in: .whitespaces)
        guard query.count >= 2, !store.isSampleMode else {
            suggestions = []
            return
        }
        try? await Task.sleep(for: .milliseconds(200))
        guard !Task.isCancelled else { return }
        let found = (try? await store.api.autocompleteContacts(query: query)) ?? []
        guard !Task.isCancelled else { return }
        let existing = Set(addresses.map { ComposeAddress.bare($0).lowercased() })
        suggestions = found.filter { !existing.contains($0.email.lowercased()) }
    }
}

private struct ImportedMediaFile: Transferable, Sendable {
    let url: URL?
    let filename: String?
    let tooLargeBytes: UInt64?

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .item) { received in
            let originalName = received.file.lastPathComponent.isEmpty ? nil : received.file.lastPathComponent
            let values = try? received.file.resourceValues(forKeys: [.fileSizeKey])
            if let size = values?.fileSize, size > MxrAPIClient.maxAttachmentBytes {
                return Self(url: nil, filename: originalName, tooLargeBytes: UInt64(size))
            }
            let ext = received.file.pathExtension
            let filename = ext.isEmpty ? UUID().uuidString : "\(UUID().uuidString).\(ext)"
            let copy = FileManager.default.temporaryDirectory.appendingPathComponent(filename)
            if FileManager.default.fileExists(atPath: copy.path) {
                try? FileManager.default.removeItem(at: copy)
            }
            try FileManager.default.copyItem(at: received.file, to: copy)
            return Self(url: copy, filename: originalName, tooLargeBytes: nil)
        }
    }
}

private struct ComposeCameraPicker: UIViewControllerRepresentable {
    let onFinish: (UIImage?) -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(onFinish: onFinish)
    }

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let picker = UIImagePickerController()
        picker.sourceType = .camera
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ uiViewController: UIImagePickerController, context: Context) {}

    final class Coordinator: NSObject, UINavigationControllerDelegate, UIImagePickerControllerDelegate {
        let onFinish: (UIImage?) -> Void

        init(onFinish: @escaping (UIImage?) -> Void) {
            self.onFinish = onFinish
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
            onFinish(nil)
        }

        func imagePickerController(
            _ picker: UIImagePickerController,
            didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]
        ) {
            let image = (info[.editedImage] ?? info[.originalImage]) as? UIImage
            onFinish(image)
        }
    }
}
