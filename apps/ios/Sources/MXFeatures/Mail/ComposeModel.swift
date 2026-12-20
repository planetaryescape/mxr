import Foundation
import SwiftUI
import UniformTypeIdentifiers

enum ComposeError: LocalizedError {
    case notOnServer
    case rejected(String)
    case blocked([String])
    case overrideNeedsSendNow

    var errorDescription: String? {
        switch self {
        case .notOnServer:
            return "The server is out of reach. The draft is saved on this phone."
        case .rejected(let reason):
            return reason
        case .blocked(let reasons):
            return reasons.isEmpty ? "Safety Check stopped this email." : reasons.joined(separator: " ")
        case .overrideNeedsSendNow:
            return "Send later cannot skip Safety Check. Send it now, or fix what Safety Check found."
        }
    }
}

@MainActor
final class UndoSendGate {
    enum State {
        case pending
        case cancelling
        case releasing
        case finished
    }

    var state: State = .pending
    var countdownTask: Task<Void, Never>?
}

@MainActor
enum HeldSendDelivery {
    struct Request: Sendable {
        let draftPath: String
        let draftID: String
        let localDraftID: String?
        let accountID: String
        let expectedRevision: Int64?
        let threadID: String?
        let replyToMessageID: String?
        let reopenKind: String
        let label: String
        let sendingMessage: String
        let sentMessage: String
        let undoReopensCompose: Bool
        let doneHere: Bool
        let overrideToken: String?
        let undoDelayOverride: Duration?

        init(
            draftPath: String,
            draftID: String,
            localDraftID: String? = nil,
            accountID: String,
            expectedRevision: Int64?,
            threadID: String?,
            replyToMessageID: String?,
            reopenKind: String,
            label: String,
            sendingMessage: String,
            sentMessage: String,
            undoReopensCompose: Bool = true,
            doneHere: Bool = false,
            overrideToken: String? = nil,
            undoDelayOverride: Duration? = nil
        ) {
            self.draftPath = draftPath
            self.draftID = draftID
            self.localDraftID = localDraftID
            self.accountID = accountID
            self.expectedRevision = expectedRevision
            self.threadID = threadID
            self.replyToMessageID = replyToMessageID
            self.reopenKind = reopenKind
            self.label = label
            self.sendingMessage = sendingMessage
            self.sentMessage = sentMessage
            self.undoReopensCompose = undoReopensCompose
            self.doneHere = doneHere
            self.overrideToken = overrideToken
            self.undoDelayOverride = undoDelayOverride
        }
    }

    static func operationID(draftID: String, expectedRevision: Int64?) -> String {
        if !draftID.isEmpty,
           !draftID.hasPrefix("draft:"),
           !draftID.hasPrefix("legacy:"),
           draftID.utf8.allSatisfy({
               ($0 >= 48 && $0 <= 57) || ($0 >= 65 && $0 <= 90) || ($0 >= 97 && $0 <= 122)
                   || $0 == 58 || $0 == 47 || $0 == 46 || $0 == 95 || $0 == 45
           }),
           let expectedRevision,
           expectedRevision >= 0 {
            return "\(draftID):\(expectedRevision)"
        }
        return UUID().uuidString
    }

    @discardableResult
    static func deliver(_ request: Request, store: AppStore) async throws -> Task<Void, Never>? {
        let operationID = Self.operationID(draftID: request.draftID, expectedRevision: request.expectedRevision)
        let seconds = max(store.undoSendSeconds, 0)

        if seconds == 0 || request.overrideToken != nil {
            let response = try await store.api.sendComposeSession(
                draftPath: request.draftPath,
                accountID: request.accountID,
                expectedRevision: request.expectedRevision,
                operationID: operationID,
                overrideSafetyToken: request.overrideToken
            )
            guard response.ok else {
                throw ComposeError.rejected(
                    response.state.map { "The server did not send it: \($0)." } ?? "The server did not send it."
                )
            }
            if let localID = request.localDraftID {
                await store.cache.deleteLocalDraft(id: localID)
            }
            if response.state == "waiting" {
                store.showToast(UndoToastState(
                    message: "Waiting for the server to send \(request.label).",
                    glyphName: MXGlyph.send.systemName,
                    canUndo: false
                ))
                await store.refreshAfterSend(draftID: nil, threadID: request.threadID)
                return nil
            }
            if let threadID = request.threadID {
                _ = store.markThreadRepliedOptimistically(
                    threadID: threadID,
                    draftID: request.draftID,
                    removeFromMailboxes: request.doneHere
                )
            } else {
                store.drafts.removeAll { $0.id == request.draftID }
            }
            await archiveIfNeeded(store: store, request: request)
            store.showToast(UndoToastState(
                message: request.sentMessage,
                glyphName: MXGlyph.send.systemName,
                canUndo: false
            ))
            await store.refreshAfterSend(draftID: request.draftID, threadID: request.threadID)
            return nil
        }

        try await store.api.scheduleSend(
            draftID: request.draftID,
            sendAt: Date().addingTimeInterval(TimeInterval(seconds) + 20),
            expectedRevision: request.expectedRevision,
            undoWindow: true
        )
        if let localID = request.localDraftID {
            await store.cache.deleteLocalDraft(id: localID)
        }
        let snapshot: ReplyOptimisticSnapshot?
        if let threadID = request.threadID {
            snapshot = store.markThreadRepliedOptimistically(
                threadID: threadID,
                draftID: request.draftID,
                removeFromMailboxes: request.doneHere
            )
        } else {
            snapshot = nil
        }

        let gate = UndoSendGate()
        let delay = request.undoDelayOverride ?? .seconds(seconds)
        let countdown = Task { @MainActor [weak store] in
            try? await Task.sleep(for: delay)
            guard let store, !Task.isCancelled, gate.state == .pending else { return }
            gate.state = .releasing
            do {
                try await store.api.cancelScheduledSend(draftID: request.draftID, undoWindow: true)
            } catch MxrAPIError.serverError(let status, _, _) where status == 404 {
                gate.state = .finished
                if let snapshot { store.restoreReplySnapshot(snapshot) }
                store.showToast(UndoToastState(
                    message: "Not sent. The draft is in Drafts.",
                    glyphName: MXGlyph.undo.systemName,
                    canUndo: false
                ))
                await store.refreshAfterSend(draftID: nil, threadID: request.threadID)
                return
            } catch MxrAPIError.serverError(let status, _, _) where status == 422 {
                gate.state = .finished
                await archiveIfNeeded(store: store, request: request)
                store.showToast(UndoToastState(
                    message: request.sentMessage,
                    glyphName: MXGlyph.send.systemName,
                    canUndo: false
                ))
                await store.refreshAfterSend(draftID: request.draftID, threadID: request.threadID)
                return
            } catch {
                gate.state = .finished
                store.showToast(UndoToastState(
                    message: "Waiting for the server to send \(request.label).",
                    glyphName: MXGlyph.send.systemName,
                    canUndo: false
                ))
                return
            }

            do {
                let response = try await store.api.sendComposeSession(
                    draftPath: request.draftPath,
                    accountID: request.accountID,
                    expectedRevision: request.expectedRevision,
                    operationID: operationID,
                    overrideSafetyToken: nil
                )
                gate.state = .finished
                guard response.ok else {
                    if let snapshot { store.restoreReplySnapshot(snapshot) }
                    MXHaptics.shared.failure()
                    store.showToast(UndoToastState(
                        message: response.state.map { "Could not send \(request.label): \($0)." } ?? "Could not send \(request.label).",
                        glyphName: MXGlyph.warning.systemName,
                        canUndo: false
                    ))
                    await store.refreshAfterSend(draftID: nil, threadID: request.threadID)
                    return
                }
                if response.state == "waiting" {
                    store.showToast(UndoToastState(
                        message: "Waiting for the server to send \(request.label).",
                        glyphName: MXGlyph.send.systemName,
                        canUndo: false
                    ))
                    await store.refreshAfterSend(draftID: nil, threadID: request.threadID)
                    return
                }
                await archiveIfNeeded(store: store, request: request)
                store.showToast(UndoToastState(
                    message: request.sentMessage,
                    glyphName: MXGlyph.send.systemName,
                    canUndo: false
                ))
                await store.refreshAfterSend(draftID: request.draftID, threadID: request.threadID)
            } catch {
                gate.state = .finished
                if let snapshot { store.restoreReplySnapshot(snapshot) }
                MXHaptics.shared.failure()
                store.showToast(UndoToastState(
                    message: "Could not send \(request.label). Your draft is still in Drafts.",
                    glyphName: MXGlyph.warning.systemName,
                    canUndo: false
                ))
                await store.refreshAfterSend(draftID: nil, threadID: request.threadID)
            }
        }
        gate.countdownTask = countdown

        store.showToast(UndoToastState(
            message: request.sendingMessage,
            glyphName: MXGlyph.send.systemName,
            canUndo: true,
            duration: TimeInterval(seconds),
            isUndoSendCountdown: true
        ) { [weak store] in
            guard let store else { return }
            guard gate.state == .pending else {
                MXHaptics.shared.failure()
                store.showToast(UndoToastState(
                    message: "Too late to undo. \(request.label) was sent.",
                    glyphName: MXGlyph.send.systemName,
                    canUndo: false
                ))
                return
            }
            gate.state = .cancelling
            gate.countdownTask?.cancel()
            do {
                try await store.api.cancelScheduledSend(draftID: request.draftID, undoWindow: true)
                gate.state = .finished
                if let snapshot { store.restoreReplySnapshot(snapshot) }
                MXHaptics.shared.undo()
                if request.undoReopensCompose {
                    store.activeCompose = ComposeTrigger(
                        kind: request.reopenKind,
                        messageID: request.replyToMessageID,
                        threadID: request.threadID,
                        draftID: request.draftID
                    )
                } else {
                    store.showToast(UndoToastState(
                        message: "Not sent. Your reply is in Drafts.",
                        glyphName: MXGlyph.undo.systemName,
                        canUndo: false
                    ))
                }
                Task { [weak store] in
                    await store?.refreshAfterSend(draftID: nil, threadID: request.threadID)
                }
            } catch {
                gate.state = .finished
                MXHaptics.shared.failure()
                store.showToast(UndoToastState(
                    message: "Too late to undo. \(request.label) was sent.",
                    glyphName: MXGlyph.send.systemName,
                    canUndo: false
                ))
                Task { [weak store] in
                    await store?.refreshAfterSend(draftID: request.draftID, threadID: request.threadID)
                }
            }
        })
        return countdown
    }

    private static func archiveIfNeeded(store: AppStore, request: Request) async {
        guard request.doneHere, let threadID = request.threadID else { return }
        let known = store.messageIDs(forThread: threadID)
        let messageIDs = known.isEmpty ? [request.replyToMessageID].compactMap { $0 } : known
        if !messageIDs.isEmpty {
            _ = try? await store.api.mutateArchive(messageIDs: messageIDs)
        }
    }
}

struct ComposeAttachment: Identifiable {
    enum UploadState: Equatable {
        case uploading
        case uploaded(path: String, sizeBytes: UInt64)
        case failed(String)
    }

    let id: UUID
    let name: String
    let mimeType: String
    let size: UInt64
    var state: UploadState
    var data: Data?

    init(id: UUID = UUID(), name: String, mimeType: String, size: UInt64, state: UploadState, data: Data?) {
        self.id = id
        self.name = name
        self.mimeType = mimeType
        self.size = size
        self.state = state
        self.data = data
    }

    var uploadedPath: String? {
        if case .uploaded(let path, _) = state { return path }
        return nil
    }

    var isUploading: Bool { state == .uploading }

    var failure: String? {
        if case .failed(let reason) = state { return reason }
        return nil
    }

    static func mimeType(forFilename name: String, contentType: UTType? = nil) -> String {
        if let mime = contentType?.preferredMIMEType { return mime }
        let ext = (name as NSString).pathExtension
        if !ext.isEmpty, let type = UTType(filenameExtension: ext), let mime = type.preferredMIMEType {
            return mime
        }
        return "application/octet-stream"
    }
}

@MainActor
@Observable
final class ComposeModel {
    var kind: String = "new"
    var accountID: String = ""
    var fromAddress: String?
    var to: [String] = []
    var cc: [String] = []
    var bcc: [String] = []
    var pendingTo = ""
    var pendingCc = ""
    var pendingBcc = ""
    var subject: String = ""
    var body: String = ""
    var threadID: String?
    var replyToMessageID: String?
    var draftPath: String?
    var draftID: String?
    var revision: Int64?
    var localDraftID: String = UUID().uuidString
    var isStarting = false
    var hasStarted = false
    private var serverSaveError: String?
    private(set) var localSaveFailed = false
    var saveError: String? {
        get { localSaveFailed ? "Couldn’t save on this phone. Keep the draft open and check your storage." : serverSaveError }
        set { serverSaveError = newValue }
    }
    var startedFromDraft = false
    var showsRecipientReview = false
    private(set) var suggestedRecipients: DraftReplyRecipients?
    private var approvedReplyList: DraftReplyRecipients?
    var attachments: [ComposeAttachment] = []

    @ObservationIgnored private weak var store: AppStore?
    @ObservationIgnored private var debounceTask: Task<Void, Never>?
    @ObservationIgnored private var saveChain: Task<Void, Never>?
    @ObservationIgnored private var startTask: Task<Void, Never>?
    @ObservationIgnored private var serverAccountID: String?
    @ObservationIgnored private var sharedPayloadID: String?
    @ObservationIgnored private var hasSavedLocally = false
    private var needsAttachmentRestore = false

    var isServerBacked: Bool { draftPath != nil && draftID != nil }

    var isEmpty: Bool {
        attachments.isEmpty && to.isEmpty && cc.isEmpty && bcc.isEmpty
            && subject.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var allRecipients: [String] { to + cc + bcc }

    var hasAnyRecipient: Bool {
        !allRecipients.isEmpty || [pendingTo, pendingCc, pendingBcc].contains { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }

    func commitRecipients() {
        ComposeAddress.commit(&pendingTo, into: &to)
        ComposeAddress.commit(&pendingCc, into: &cc)
        ComposeAddress.commit(&pendingBcc, into: &bcc)
    }

    var uploadedAttachmentPaths: [String] { attachments.compactMap(\.uploadedPath) }

    var uploadingCount: Int { attachments.filter(\.isUploading).count }

    var failedAttachments: [ComposeAttachment] { attachments.filter { $0.failure != nil } }

    @discardableResult
    func addAttachment(name: String, mimeType: String, data: Data) -> String? {
        guard !needsAttachmentRestore else { return "Reconnect and reopen the draft to check its attachments." }
        guard data.count <= MxrAPIClient.maxAttachmentBytes else {
            return "\(name) is \(MailText.bytes(UInt64(data.count))). Attachments must be 25 MB or smaller."
        }
        guard !data.isEmpty else {
            return "\(name) is empty, so it was not attached."
        }
        let item = ComposeAttachment(
            name: name,
            mimeType: mimeType,
            size: UInt64(data.count),
            state: .uploading,
            data: data
        )
        attachments.append(item)
        Task { [weak self] in await self?.upload(item.id) }
        return nil
    }

    func retryAttachment(_ id: UUID) {
        guard let index = attachments.firstIndex(where: { $0.id == id }), attachments[index].failure != nil else { return }
        attachments[index].state = .uploading
        Task { [weak self] in await self?.upload(id) }
    }

    func removeAttachment(_ id: UUID) {
        guard let index = attachments.firstIndex(where: { $0.id == id }) else { return }
        let removed = attachments.remove(at: index)
        guard removed.uploadedPath != nil || removed.isUploading else { return }
        Task { [weak self] in await self?.saveNow() }
    }

    private func upload(_ id: UUID) async {
        let previous = saveChain
        let task = Task { [weak self] in
            await previous?.value
            await self?.performUpload(id)
        }
        saveChain = task
        await task.value
    }

    private func performUpload(_ id: UUID) async {
        await startTask?.value
        guard let index = attachments.firstIndex(where: { $0.id == id }) else { return }
        let item = attachments[index]
        guard let data = item.data else {
            setAttachment(id, state: .failed("The file is no longer on this phone. Remove it and attach it again."))
            return
        }
        guard let store, let creds = store.credentials else {
            setAttachment(id, state: .failed("Not signed in."))
            return
        }
        if creds.isSampleMode {
            setAttachment(id, state: .uploaded(path: "sample:\(item.name)", sizeBytes: item.size), dropData: true)
            await saveLocally(store, namespace: creds.cacheNamespace)
            return
        }
        if !isServerBacked || (serverAccountID != nil && serverAccountID != accountID) {
            await performSave(requireServer: true)
            if let saveError {
                setAttachment(id, state: .failed(saveError))
                return
            }
            if suggestedRecipients != nil {
                showsRecipientReview = true
                setAttachment(id, state: .failed("Check the recipients, then retry the upload."))
                return
            }
        }
        guard let draftPath, let draftID else {
            setAttachment(id, state: .failed("Reconnect to upload this file."))
            return
        }
        let uploadAccountID = serverAccountID.flatMap { $0.isEmpty ? nil : $0 } ?? accountID
        do {
            let uploaded = try await store.api.uploadComposeAttachment(
                draftPath: draftPath,
                accountID: uploadAccountID,
                draftID: draftID,
                filename: item.name,
                mimeType: item.mimeType,
                data: data
            )
            revision = uploaded.revision
            if !uploaded.draft_id.isEmpty { self.draftID = uploaded.draft_id }
            setAttachment(id, state: .uploaded(path: uploaded.path, sizeBytes: uploaded.size_bytes), dropData: true)
            await saveLocally(store, namespace: creds.cacheNamespace)
            cleanupSharedPayloadIfUploaded()
        } catch is CancellationError {
            setAttachment(id, state: .failed("Upload stopped."))
        } catch {
            setAttachment(id, state: .failed(error.localizedDescription))
        }
    }

    private func setAttachment(_ id: UUID, state: ComposeAttachment.UploadState, dropData: Bool = false) {
        guard let index = attachments.firstIndex(where: { $0.id == id }) else { return }
        attachments[index].state = state
        if dropData { attachments[index].data = nil }
    }

    func start(trigger: ComposeTrigger, store: AppStore, protectExistingReply: Bool = false) async {
        guard !hasStarted else { return }
        hasStarted = true
        self.store = store
        let task = Task { @MainActor [weak self] in
            guard let self else { return }
            await self.performStart(trigger: trigger, store: store, protectExistingReply: protectExistingReply)
        }
        startTask = task
        await task.value
    }

    private func cleanupSharedPayloadIfUploaded() {
        guard let sharedID = sharedPayloadID else { return }
        if uploadingCount == 0 && failedAttachments.isEmpty {
            MXSharedCompose.cleanup(id: sharedID)
            sharedPayloadID = nil
        }
    }

    private func performStart(trigger: ComposeTrigger, store: AppStore, protectExistingReply: Bool) async {
        kind = trigger.kind
        threadID = trigger.threadID
        replyToMessageID = trigger.messageID
        sharedPayloadID = trigger.sharedPayloadID
        accountID = store.selectedAccountID ?? store.accounts.first?.id ?? ""
        fromAddress = store.account(for: accountID)?.email
        isStarting = true
        defer { isStarting = false }
        guard let creds = store.credentials else { return }
        let namespace = creds.cacheNamespace

        if let draftID = trigger.draftID {
            startedFromDraft = true
            let local = await store.cache.listLocalDrafts(namespace: namespace).first { $0.id == draftID }
            if local?.suggestedRecipients == nil, !creds.isSampleMode,
               let session = try? await store.api.restoreComposeSession(draftID: draftID) {
                apply(session)
                localDraftID = session.draftId
                enqueueInitialAttachments(trigger.initialAttachments)
                return
            }
            if let local {
                apply(local)
            } else if creds.isSampleMode, let sample = store.drafts.first(where: { $0.id == draftID }) {
                accountID = sample.account_id
                fromAddress = store.account(for: sample.account_id)?.email
                to = sample.recipients
                subject = sample.subject
                body = SampleMailboxProvider.draftBody(id: draftID)
            }
            enqueueInitialAttachments(trigger.initialAttachments)
            return
        }

        if trigger.kind == "reply" || trigger.kind == "reply_all", let threadID = trigger.threadID,
           let local = await store.cache.loadLocalDraft(forThread: threadID, namespace: namespace) {
            startedFromDraft = true
            apply(local)
            if needsAttachmentRestore,
               let session = try? await store.api.restoreComposeSession(draftID: local.id),
               session.draftId == local.id, session.revision == local.serverRevision, !session.draftPath.isEmpty {
                draftPath = session.draftPath
                restoreAttachments(session.frontmatter.attach)
                needsAttachmentRestore = false
                saveError = nil
                await saveLocally(store, namespace: namespace)
            }
            if let initialBody = trigger.initialBody, !initialBody.isEmpty, !body.contains(initialBody) {
                body = initialBody
            }
            enqueueInitialAttachments(trigger.initialAttachments)
            return
        }

        if !creds.isSampleMode {
            do {
                let session = try await store.api.startComposeSession(kind: trigger.kind, messageID: trigger.messageID, to: trigger.initialTo)
                if protectExistingReply && hasSeparateReply(session) {
                    await addressFromThread(trigger)
                    return
                }
                apply(session)
                localDraftID = session.draftId
                if let initialSubject = trigger.initialSubject, !initialSubject.isEmpty {
                    subject = initialSubject
                }
                if let initialBody = trigger.initialBody, !initialBody.isEmpty {
                    body = body.isEmpty ? initialBody : initialBody + "\n\n" + body
                }
                if !subject.isEmpty || !body.isEmpty {
                    scheduleSave()
                }
                enqueueInitialAttachments(trigger.initialAttachments)
                return
            } catch {
                saveError = "The server is out of reach. This draft stays on this phone for now."
            }
        }

        if let initialTo = trigger.initialTo, !initialTo.isEmpty {
            to = initialTo.split(whereSeparator: { $0 == "," || $0 == ";" })
                .map { $0.trimmingCharacters(in: .whitespaces) }
                .filter { !$0.isEmpty }
        }
        subject = trigger.initialSubject ?? ""
        body = trigger.initialBody ?? ""
        await addressFromThread(trigger)
        enqueueInitialAttachments(trigger.initialAttachments)
    }

    private func addressFromThread(_ trigger: ComposeTrigger) async {
        guard trigger.kind != "new", let store, let threadID = trigger.threadID,
              let thread = await store.loadThread(threadID: threadID) else { return }
        let rows = thread.messages.sorted { $0.date < $1.date }
        guard let source = rows.first(where: { $0.id == trigger.messageID }) ?? rows.last else { return }
        let own = Set(store.accounts.map { ComposeAddress.bare($0.email).lowercased() })
        let addressing = ReplyAddressing(kind: trigger.kind, message: source, ownAddresses: own)
        if to.isEmpty { to = addressing.to }
        if cc.isEmpty { cc = addressing.cc }
        if subject.isEmpty { subject = addressing.subject }
        if !source.account_id.isEmpty, let account = store.account(for: source.account_id) {
            accountID = account.id
            fromAddress = account.email
        }
    }

    private func enqueueInitialAttachments(_ initial: [InitialComposeAttachment]) {
        guard !initial.isEmpty else { return }
        var problems: [String] = []
        for item in initial {
            if let problem = addAttachment(name: item.name, mimeType: item.mimeType, data: item.data) {
                problems.append(problem)
            }
        }
        if !problems.isEmpty {
            saveError = problems.joined(separator: " ")
        }
        cleanupSharedPayloadIfUploaded()
    }

    private func apply(_ session: MxrComposeSession) {
        if !session.accountId.isEmpty {
            accountID = session.accountId
            serverAccountID = session.accountId
        }
        fromAddress = session.frontmatter.from ?? fromAddress
        to = session.frontmatter.to
        cc = session.frontmatter.cc
        bcc = session.frontmatter.bcc
        subject = session.frontmatter.subject
        body = session.bodyMarkdown
        draftPath = session.draftPath.isEmpty ? nil : session.draftPath
        draftID = session.draftId
        revision = session.revision
        restoreAttachments(session.frontmatter.attach)
        if let sessionKind = session.kind, !sessionKind.isEmpty { kind = sessionKind }
    }

    private func restoreAttachments(_ paths: [String]) {
        attachments = paths.map { path in
            let name = path.hasPrefix("sample:") ? String(path.dropFirst("sample:".count)) : (path as NSString).lastPathComponent
            return ComposeAttachment(
                name: name,
                mimeType: ComposeAttachment.mimeType(forFilename: name),
                size: 0,
                state: .uploaded(path: path, sizeBytes: 0),
                data: nil
            )
        }
    }

    private func apply(_ local: LocalDraftRecord) {
        localDraftID = local.id
        hasSavedLocally = true
        if !local.accountID.isEmpty { accountID = local.accountID }
        fromAddress = store?.account(for: accountID)?.email ?? fromAddress
        threadID = local.threadID ?? threadID
        replyToMessageID = local.replyToMessageID ?? replyToMessageID
        kind = local.kind ?? kind
        suggestedRecipients = local.suggestedRecipients
        to = local.to
        cc = local.cc
        bcc = local.bcc
        subject = local.subject
        body = local.bodyMarkdown
        draftPath = local.serverDraftPath
        revision = local.serverRevision
        draftID = local.serverDraftPath == nil ? nil : local.id
        needsAttachmentRestore = draftID != nil && local.attachmentPaths == nil
        if needsAttachmentRestore {
            saveError = "Couldn’t check the attachments. Reopen the draft when you’re online."
        } else {
            restoreAttachments(local.attachmentPaths ?? [])
        }
    }

    func scheduleSave() {
        guard hasStarted, !isStarting else { return }
        debounceTask?.cancel()
        debounceTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(600))
            guard !Task.isCancelled else { return }
            await self?.saveNow()
        }
    }

    func saveNow(requireServer: Bool = false) async {
        debounceTask?.cancel()
        let previous = saveChain
        let task = Task { [weak self] in
            await previous?.value
            await self?.startTask?.value
            await self?.performSave(requireServer: requireServer)
        }
        saveChain = task
        await task.value
    }

    private func saveLocally(_ store: AppStore, namespace: String, replacing previousID: String? = nil) async {
        let record = LocalDraftRecord(
            id: localDraftID,
            namespace: namespace,
            accountID: accountID,
            threadID: threadID,
            replyToMessageID: replyToMessageID,
            kind: kind,
            suggestedRecipients: suggestedRecipients,
            to: to,
            cc: cc,
            bcc: bcc,
            subject: subject,
            bodyMarkdown: body,
            attachmentPaths: needsAttachmentRestore ? nil : uploadedAttachmentPaths,
            serverDraftPath: draftPath,
            serverRevision: revision
        )
        let saved = await store.cache.saveLocalDraft(record, replacing: previousID)
        localSaveFailed = !saved
        if saved { hasSavedLocally = true }
    }

    private func hasSeparateReply(_ session: MxrComposeSession) -> Bool {
        guard kind == "reply" || kind == "reply_all" else { return false }
        guard !session.bodyMarkdown.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !session.frontmatter.attach.isEmpty || !session.frontmatter.bcc.isEmpty else { return false }
        saveError = "Another reply is in Drafts. Check it before retrying. This reply stays on your phone."
        return true
    }

    private func startServerDraft(_ store: AppStore, namespace: String) async throws {
        let session = try await store.api.startComposeSession(kind: kind, messageID: replyToMessageID, to: to.first)
        guard !session.draftId.isEmpty, !session.draftPath.isEmpty else { throw ComposeError.notOnServer }
        guard !hasSeparateReply(session) else { return }
        saveError = nil
        if kind == "reply" || kind == "reply_all" {
            let suggested = DraftReplyRecipients(to: session.frontmatter.to, cc: session.frontmatter.cc)
            if !suggested.matches(to: to, cc: cc),
               approvedReplyList?.matches(to: suggested.to, cc: suggested.cc) != true {
                suggestedRecipients = suggested
                await saveLocally(store, namespace: namespace)
                return
            }
        }
        let previousID = localDraftID
        draftPath = session.draftPath
        draftID = session.draftId
        localDraftID = session.draftId
        revision = session.revision
        serverAccountID = session.accountId
        if accountID.isEmpty { accountID = session.accountId }
        await saveLocally(store, namespace: namespace, replacing: previousID)
    }

    private func performSave(requireServer: Bool) async {
        guard let store, let creds = store.credentials else { return }
        if isEmpty && !hasSavedLocally && !startedFromDraft { return }
        await saveLocally(store, namespace: creds.cacheNamespace)
        guard !needsAttachmentRestore, !creds.isSampleMode, suggestedRecipients == nil else { return }
        do {
            if requireServer && !isServerBacked {
                try await startServerDraft(store, namespace: creds.cacheNamespace)
            }
            guard let draftPath, suggestedRecipients == nil else { return }
            let session = try await store.api.updateComposeSession(
                draftPath: draftPath,
                accountID: accountID,
                expectedRevision: revision,
                from: fromAddress,
                to: to,
                cc: cc,
                bcc: bcc,
                subject: subject,
                body: body,
                attach: uploadedAttachmentPaths
            )
            revision = session.revision
            if !session.draftPath.isEmpty { self.draftPath = session.draftPath }
            if !session.accountId.isEmpty { self.serverAccountID = session.accountId }
            saveError = nil
            await saveLocally(store, namespace: creds.cacheNamespace)
        } catch {
            saveError = "Saved on this phone. The server copy did not update."
        }
    }

    func discard() async {
        debounceTask?.cancel()
        await saveChain?.value
        if let sharedID = sharedPayloadID {
            MXSharedCompose.cleanup(id: sharedID)
            sharedPayloadID = nil
        }
        guard let store else { return }
        await store.cache.deleteLocalDraft(id: localDraftID)
        if let draftPath, !store.isSampleMode {
            await store.api.discardComposeSession(draftPath: draftPath, expectedRevision: revision)
        }
        if let draftID {
            store.drafts.removeAll { $0.id == draftID }
        }
    }

    func chooseReplyRecipients(useServer: Bool) {
        guard let suggestedRecipients else { return }
        if useServer {
            to = suggestedRecipients.to
            cc = suggestedRecipients.cc
        }
        approvedReplyList = suggestedRecipients
        self.suggestedRecipients = nil
        showsRecipientReview = false
        scheduleSave()
    }

    private func saveForSend() async throws {
        await saveNow(requireServer: true)
        if let saveError { throw ComposeError.rejected(saveError) }
        if suggestedRecipients != nil {
            showsRecipientReview = true
            throw ComposeError.rejected("Check the recipients, then tap Send again.")
        }
    }

    func safetyCheck() async throws -> MxrSafetyReport {
        try await saveForSend()
        guard let store, let draftPath else { throw ComposeError.notOnServer }
        return try await store.api.safetyCheckCompose(draftPath: draftPath, accountID: accountID, expectedRevision: revision)
    }

    func deliver(overrideToken: String?, sendAt: Date?, doneHere: Bool) async throws {
        try await saveForSend()
        guard let store, let draftPath, let draftID else { throw ComposeError.notOnServer }
        let label = subject.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "No subject" : subject
        let localID = localDraftID
        let reopenKind = kind
        let reopenThread = threadID
        let reopenMessage = replyToMessageID

        if overrideToken != nil, sendAt != nil {
            throw ComposeError.overrideNeedsSendNow
        }

        if let sendAt {
            try await store.api.scheduleSend(draftID: draftID, sendAt: sendAt, expectedRevision: revision, undoWindow: false)
            await store.cache.deleteLocalDraft(id: localID)
            store.showToast(UndoToastState(message: "Sends \(MXDate.received(sendAt)): \(label)", glyphName: MXGlyph.calendar.systemName) { [weak store] in
                guard let store else { return }
                do {
                    try await store.api.cancelScheduledSend(draftID: draftID, undoWindow: false)
                    MXHaptics.shared.undo()
                    store.activeCompose = ComposeTrigger(kind: reopenKind, messageID: reopenMessage, threadID: reopenThread, draftID: draftID)
                } catch {
                    MXHaptics.shared.failure()
                    store.showToast(UndoToastState(message: "Could not cancel the scheduled send. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
                }
            })
            if doneHere, let reopenThread {
                let known = store.messageIDs(forThread: reopenThread)
                let messageIDs = known.isEmpty ? [reopenMessage].compactMap { $0 } : known
                store.removeThreadsFromMailboxes([reopenThread])
                if !messageIDs.isEmpty {
                    _ = try? await store.api.mutateArchive(messageIDs: messageIDs)
                }
            }
            await store.refreshAfterSend(draftID: draftID, threadID: reopenThread)
            return
        }

        let seconds = max(store.undoSendSeconds, 0)
        try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: draftPath,
                draftID: draftID,
                localDraftID: localID,
                accountID: accountID,
                expectedRevision: revision,
                threadID: reopenThread,
                replyToMessageID: reopenMessage,
                reopenKind: reopenKind,
                label: label,
                sendingMessage: "Sending in \(seconds)s",
                sentMessage: "Sent: \(label)",
                undoReopensCompose: true,
                doneHere: doneHere,
                overrideToken: overrideToken
            ),
            store: store
        )
    }
}

enum ComposeAddress {
    static func commit(_ input: inout String, into addresses: inout [String]) {
        let address = input.trimmingCharacters(in: CharacterSet(charactersIn: " ,;\n\t"))
        input = ""
        guard !address.isEmpty else { return }
        let email = bare(address).lowercased()
        guard !addresses.contains(where: { bare($0).lowercased() == email }) else { return }
        addresses.append(address)
    }

    static func bare(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if let open = trimmed.lastIndex(of: "<"), let close = trimmed.lastIndex(of: ">"), open < close {
            return String(trimmed[trimmed.index(after: open)..<close]).trimmingCharacters(in: .whitespaces)
        }
        return trimmed
    }

    static func isValid(_ raw: String) -> Bool {
        let address = bare(raw)
        let parts = address.split(separator: "@", omittingEmptySubsequences: false)
        guard parts.count == 2, !parts[0].isEmpty, parts[1].contains("."),
              !parts[1].hasPrefix("."), !parts[1].hasSuffix("."),
              !address.contains(where: { $0.isWhitespace }) else { return false }
        return true
    }
}

extension DraftReplyRecipients {
    func matches(to: [String], cc: [String]) -> Bool {
        func addresses(_ values: [String]) -> Set<String> {
            Set(values.map { ComposeAddress.bare($0).lowercased() })
        }
        return addresses(self.to) == addresses(to) && addresses(self.cc) == addresses(cc)
    }

    var summary: String {
        let primary = to.isEmpty ? "No To address" : "To \(to.joined(separator: ", "))"
        return cc.isEmpty ? primary : primary + "\nCc \(cc.joined(separator: ", "))"
    }
}

struct ReplyAddressing: Equatable {
    let to: [String]
    let cc: [String]
    let subject: String

    init(kind: String, message: MxrMessageRow, ownAddresses: Set<String>) {
        let senderRaw = message.sender_detail.flatMap { $0.contains("@") ? $0 : nil } ?? message.sender
        let sender = ComposeAddress.bare(senderRaw)
        let fromMe = ownAddresses.contains(sender.lowercased())
        let recipients = message.to.map { ComposeAddress.bare($0.email) }
        let copied = message.cc.map { ComposeAddress.bare($0.email) }
        var seen = Set<String>()
        func keep(_ list: [String], includeOwn: Bool = false) -> [String] {
            list.filter { address in
                let key = address.lowercased()
                return ComposeAddress.isValid(address) && (includeOwn || !ownAddresses.contains(key)) && seen.insert(key).inserted
            }
        }
        if kind == "forward" {
            to = []
            cc = []
        } else if fromMe {
            var primary = keep(recipients)
            if primary.isEmpty { primary = keep(copied) }
            if primary.isEmpty { primary = keep(recipients, includeOwn: true) }
            if primary.isEmpty { primary = keep([sender], includeOwn: true) }
            to = primary
            cc = kind == "reply_all" ? keep(copied) : []
        } else {
            to = keep([sender])
            cc = kind == "reply_all" ? keep(recipients + copied) : []
        }
        subject = Self.subject(message.subject, kind: kind)
    }

    static func subject(_ original: String, kind: String) -> String {
        let trimmed = original.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return "" }
        let lower = trimmed.lowercased()
        if kind == "forward" {
            return lower.hasPrefix("fwd:") || lower.hasPrefix("fw:") ? trimmed : "Fwd: " + trimmed
        }
        return lower.hasPrefix("re:") ? trimmed : "Re: " + trimmed
    }
}
