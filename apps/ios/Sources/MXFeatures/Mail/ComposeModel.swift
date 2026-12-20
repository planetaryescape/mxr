import Foundation
import SwiftUI
import UniformTypeIdentifiers

enum ComposeError: LocalizedError {
    case notOnServer
    case mailboxChanged
    case rejected(String)
    case blocked([String])
    case overrideNeedsSendNow

    var errorDescription: String? {
        switch self {
        case .notOnServer:
            return "The server is out of reach. The draft is saved on this phone."
        case .mailboxChanged:
            return "The connected mailbox changed. Copy your text before reopening the original mailbox."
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
final class DraftProfile {
    let namespace: String
    let api: MxrAPIClient
    private let credentials: MxrCredentials
    private weak var source: AppStore?

    init?(store: AppStore) {
        guard !store.isSigningOut, let credentials = store.credentials else { return nil }
        self.source = store
        self.credentials = credentials
        self.namespace = credentials.cacheNamespace
        self.api = MxrAPIClient(boundTo: credentials, sharingTransportWith: store.api)
    }

    static func openingComposer(store: AppStore) -> DraftProfile? {
        store.syncClientCredentials()
        return DraftProfile(store: store)
    }

    private func matches(_ current: MxrCredentials) -> Bool {
        current.cacheNamespace == namespace && credentials.accessToken == current.accessToken
    }

    var store: AppStore? {
        guard let source, !source.isSigningOut, let current = source.credentials, matches(current) else { return nil }
        if !current.isSampleMode, let active = source.api.currentCredentials(), !matches(active) { return nil }
        return source
    }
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
        guard let profile = DraftProfile(store: store) else { throw ComposeError.notOnServer }
        guard profile.store === store else { throw ComposeError.mailboxChanged }
        let operationID = Self.operationID(draftID: request.draftID, expectedRevision: request.expectedRevision)
        let seconds = max(store.undoSendSeconds, 0)

        if seconds == 0 || request.overrideToken != nil {
            let response = try await profile.api.sendComposeSession(
                draftPath: request.draftPath,
                accountID: request.accountID,
                expectedRevision: request.expectedRevision,
                operationID: operationID,
                overrideSafetyToken: request.overrideToken
            )
            guard profile.store != nil else { return nil }
            guard response.ok else {
                throw ComposeError.rejected(
                    response.state.map { "The server did not send it: \($0)." } ?? "The server did not send it."
                )
            }
            if let localID = request.localDraftID {
                await store.cache.deleteLocalDraft(id: localID, namespace: profile.namespace)
            }
            guard profile.store != nil else { return nil }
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
            await archiveIfNeeded(profile: profile, request: request)
            guard profile.store != nil else { return nil }
            store.showToast(UndoToastState(
                message: request.sentMessage,
                glyphName: MXGlyph.send.systemName,
                canUndo: false
            ))
            await store.refreshAfterSend(draftID: request.draftID, threadID: request.threadID)
            return nil
        }

        try await profile.api.scheduleSend(
            draftID: request.draftID,
            sendAt: Date().addingTimeInterval(TimeInterval(seconds) + 20),
            expectedRevision: request.expectedRevision,
            undoWindow: true
        )
        guard profile.store != nil else { return nil }
        if let localID = request.localDraftID {
            await store.cache.deleteLocalDraft(id: localID, namespace: profile.namespace)
        }
        guard profile.store != nil else { return nil }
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
        let countdown = Task { @MainActor in
            try? await Task.sleep(for: delay)
            guard let store = profile.store, !Task.isCancelled, gate.state == .pending else { return }
            gate.state = .releasing
            do {
                try await profile.api.cancelScheduledSend(draftID: request.draftID, undoWindow: true)
                guard profile.store != nil else { return }
            } catch MxrAPIError.serverError(let status, _, _) where status == 404 {
                gate.state = .finished
                guard profile.store != nil else { return }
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
                guard profile.store != nil else { return }
                await archiveIfNeeded(profile: profile, request: request)
                guard profile.store != nil else { return }
                store.showToast(UndoToastState(
                    message: request.sentMessage,
                    glyphName: MXGlyph.send.systemName,
                    canUndo: false
                ))
                await store.refreshAfterSend(draftID: request.draftID, threadID: request.threadID)
                return
            } catch {
                gate.state = .finished
                guard profile.store != nil else { return }
                store.showToast(UndoToastState(
                    message: "Waiting for the server to send \(request.label).",
                    glyphName: MXGlyph.send.systemName,
                    canUndo: false
                ))
                return
            }

            do {
                let response = try await profile.api.sendComposeSession(
                    draftPath: request.draftPath,
                    accountID: request.accountID,
                    expectedRevision: request.expectedRevision,
                    operationID: operationID,
                    overrideSafetyToken: nil
                )
                gate.state = .finished
                guard profile.store != nil else { return }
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
                await archiveIfNeeded(profile: profile, request: request)
                guard profile.store != nil else { return }
                store.showToast(UndoToastState(
                    message: request.sentMessage,
                    glyphName: MXGlyph.send.systemName,
                    canUndo: false
                ))
                await store.refreshAfterSend(draftID: request.draftID, threadID: request.threadID)
            } catch {
                gate.state = .finished
                guard profile.store != nil else { return }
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
        ) {
            guard let store = profile.store else { return }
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
                try await profile.api.cancelScheduledSend(draftID: request.draftID, undoWindow: true)
                gate.state = .finished
                guard profile.store != nil else { return }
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
                Task {
                    await profile.store?.refreshAfterSend(draftID: nil, threadID: request.threadID)
                }
            } catch {
                gate.state = .finished
                guard profile.store != nil else { return }
                MXHaptics.shared.failure()
                store.showToast(UndoToastState(
                    message: "Too late to undo. \(request.label) was sent.",
                    glyphName: MXGlyph.send.systemName,
                    canUndo: false
                ))
                Task {
                    await profile.store?.refreshAfterSend(draftID: request.draftID, threadID: request.threadID)
                }
            }
        })
        return countdown
    }

    private static func archiveIfNeeded(profile: DraftProfile, request: Request) async {
        guard let store = profile.store, request.doneHere, let threadID = request.threadID else { return }
        let known = store.messageIDs(forThread: threadID)
        let messageIDs = known.isEmpty ? [request.replyToMessageID].compactMap { $0 } : known
        if !messageIDs.isEmpty {
            _ = try? await profile.api.mutateArchive(messageIDs: messageIDs)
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
    private static let pendingEditsNotice = "This phone has edits that the server hasn’t saved yet."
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

    @ObservationIgnored private(set) var profile: DraftProfile?
    private var store: AppStore? { profile?.store }
    @ObservationIgnored private var debounceTask: Task<Void, Never>?
    @ObservationIgnored private var saveChain: Task<Void, Never>?
    @ObservationIgnored private var startTask: Task<Void, Never>?
    @ObservationIgnored private var serverAccountID: String?
    @ObservationIgnored private var sharedPayloadID: String?
    @ObservationIgnored private var hasSavedLocally = false
    @ObservationIgnored private var syncedContents: DraftContents?
    private(set) var serverDraftChanged = false
    private var needsAttachmentRestore = false

    private struct DraftContents: Equatable {
        let accountID: String
        let from: String?
        let to: [String]
        let cc: [String]
        let bcc: [String]
        let subject: String
        let body: String
        let attachments: [String]
    }

    private var contents: DraftContents {
        DraftContents(
            accountID: accountID, from: fromAddress, to: to, cc: cc, bcc: bcc,
            subject: subject, body: body, attachments: uploadedAttachmentPaths
        )
    }

    init(profile: DraftProfile? = nil) {
        self.profile = profile
    }

    var isServerBacked: Bool { draftPath != nil && draftID != nil }

    var isEmpty: Bool {
        attachments.isEmpty && to.isEmpty && cc.isEmpty && bcc.isEmpty
            && subject.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var allRecipients: [String] { to + cc + bcc }

    var replyRecipientSummary: String {
        let visible = DraftReplyRecipients(to: to, cc: cc).summary
        return bcc.isEmpty ? visible : visible + "\nBcc \(bcc.joined(separator: ", "))"
    }

    func replyAudienceChange(for requestedKind: String) -> String? {
        guard (requestedKind == "reply" && kind == "reply_all") || (requestedKind == "reply_all" && kind == "reply") else { return nil }
        let action = requestedKind == "reply_all" ? "Reply all" : "Reply"
        return "You chose \(action). Your draft has its own recipient list.\n\n\(replyRecipientSummary)"
    }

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
        guard let profile, let store = profile.store, let creds = store.credentials else {
            setAttachment(id, state: .failed("Not signed in."))
            return
        }
        if creds.isSampleMode {
            setAttachment(id, state: .uploaded(path: "sample:\(item.name)", sizeBytes: item.size), dropData: true)
            await saveLocally()
            return
        }
        if syncedContents == nil || needsAttachmentRestore || !isServerBacked || (serverAccountID != nil && serverAccountID != accountID) {
            await performSave(requireServer: true)
            if let serverSaveError {
                setAttachment(id, state: .failed(serverSaveError))
                return
            }
            if suggestedRecipients != nil {
                showsRecipientReview = true
                setAttachment(id, state: .failed("Check the recipients, then retry the upload."))
                return
            }
        }
        guard profile.store != nil, !needsAttachmentRestore, !serverDraftChanged, let draftPath, let draftID else {
            setAttachment(id, state: .failed("Reconnect to upload this file."))
            return
        }
        let uploadAccountID = serverAccountID.flatMap { $0.isEmpty ? nil : $0 } ?? accountID
        do {
            let uploaded = try await profile.api.uploadComposeAttachment(
                draftPath: draftPath,
                accountID: uploadAccountID,
                draftID: draftID,
                filename: item.name,
                mimeType: item.mimeType,
                data: data
            )
            guard profile.store != nil else { return }
            revision = uploaded.revision
            if !uploaded.draft_id.isEmpty { self.draftID = uploaded.draft_id }
            setAttachment(id, state: .uploaded(path: uploaded.path, sizeBytes: uploaded.size_bytes), dropData: true)
            await saveLocally()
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
        isStarting = true
        if profile == nil { profile = DraftProfile.openingComposer(store: store) }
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
        defer { isStarting = false }
        guard let profile, profile.store === store else {
            saveError = ComposeError.mailboxChanged.localizedDescription
            return
        }
        kind = trigger.kind
        threadID = trigger.threadID
        replyToMessageID = trigger.messageID
        sharedPayloadID = trigger.sharedPayloadID
        accountID = store.selectedAccountID ?? store.accounts.first?.id ?? ""
        fromAddress = store.account(for: accountID)?.email
        guard let creds = store.credentials else { return }
        let namespace = creds.cacheNamespace

        if let draftID = trigger.draftID {
            startedFromDraft = true
            let local = await store.cache.listLocalDrafts(namespace: namespace).first { $0.id == draftID }
            guard profile.store != nil else { return }
            let canRestore = local == nil || (local?.serverDraftPath != nil && local?.suggestedRecipients == nil)
            let session = canRestore && !creds.isSampleMode
                ? try? await profile.api.restoreComposeSession(draftID: draftID) : nil
            guard profile.store != nil else { return }
            if let session, session.draftId == draftID, !session.draftPath.isEmpty {
                restore(session, local: local)
            } else if let local {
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
            guard profile.store != nil else { return }
            startedFromDraft = true
            apply(local)
            if needsAttachmentRestore { await restoreMissingAttachments() }
            if let initialBody = trigger.initialBody, !initialBody.isEmpty, !body.contains(initialBody) {
                body = initialBody
            }
            enqueueInitialAttachments(trigger.initialAttachments)
            return
        }

        guard profile.store != nil else { return }
        if !creds.isSampleMode {
            do {
                let session = try await profile.api.startComposeSession(kind: trigger.kind, messageID: trigger.messageID, to: trigger.initialTo)
                guard profile.store != nil else { return }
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
              let thread = await store.loadThread(threadID: threadID), profile?.store != nil else { return }
        let rows = thread.messages.sorted { $0.date < $1.date }
        guard let source = rows.first(where: { $0.id == trigger.messageID }) ?? rows.last else { return }
        let own = store.ownedAddresses(for: source.account_id)
        let replyTo = thread.body(for: source.id)?.metadata?.reply_to ?? []
        let addressing = ReplyAddressing(kind: trigger.kind, message: source, replyTo: replyTo, ownAddresses: own)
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

    private func restore(_ session: MxrComposeSession, local: LocalDraftRecord?) {
        threadID = local?.threadID ?? threadID
        replyToMessageID = local?.replyToMessageID ?? replyToMessageID
        guard let local, local.hasUnsyncedChanges != false || (local.serverRevision ?? 0) > session.revision else {
            apply(session)
            localDraftID = session.draftId
            return
        }
        apply(local)
        guard session.revision == local.serverRevision else {
            markServerDraftChanged()
            return
        }
        draftPath = session.draftPath
        serverAccountID = session.accountId
        if needsAttachmentRestore {
            restoreAttachments(session.frontmatter.attach)
            needsAttachmentRestore = false
        }
        if let restoredKind = session.composeKind, !restoredKind.isEmpty, restoredKind != "new" {
            kind = restoredKind
        }
        saveError = Self.pendingEditsNotice
    }

    private func markServerDraftChanged() {
        serverDraftChanged = true
        saveError = "The server draft changed. Copy your edits, then discard the phone copy to see the server draft."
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
        if let sessionKind = session.composeKind, !sessionKind.isEmpty { kind = sessionKind }
        syncedContents = contents
    }

    private func restoreAttachments(_ paths: [String]) {
        let pending = attachments.filter { $0.uploadedPath == nil }
        attachments = paths.map { path in
            let name = path.hasPrefix("sample:") ? String(path.dropFirst("sample:".count)) : (path as NSString).lastPathComponent
            return ComposeAttachment(
                name: name,
                mimeType: ComposeAttachment.mimeType(forFilename: name),
                size: 0,
                state: .uploaded(path: path, sizeBytes: 0),
                data: nil
            )
        } + pending
    }

    private func restoreMissingAttachments() async {
        guard let profile, profile.store != nil, let draftID else { return }
        do {
            let session = try await profile.api.restoreComposeSession(draftID: draftID)
            guard profile.store != nil else { return }
            guard session.draftId == draftID, !session.draftPath.isEmpty,
                  let revision, session.revision == revision else {
                markServerDraftChanged()
                return
            }
            draftPath = session.draftPath
            restoreAttachments(session.frontmatter.attach)
            needsAttachmentRestore = false
            serverDraftChanged = false
            saveError = nil
            await saveLocally()
        } catch {
            saveError = "Couldn’t check attachments. Reconnect and try again."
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
            saveError = "Connect to check attachments, then try again."
        } else {
            restoreAttachments(local.attachmentPaths ?? [])
            if isServerBacked && local.hasUnsyncedChanges == true {
                saveError = Self.pendingEditsNotice
            }
        }
        if local.hasUnsyncedChanges == false { syncedContents = contents }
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

    private func saveLocally() async {
        guard let profile, let store = profile.store else { return }
        let record = LocalDraftRecord(
            id: draftID ?? localDraftID,
            namespace: profile.namespace,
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
            serverRevision: revision,
            hasUnsyncedChanges: syncedContents != contents
        )
        let saved = await store.cache.saveLocalDraft(record, replacing: localDraftID)
        localSaveFailed = !saved
        if saved {
            localDraftID = record.id
            hasSavedLocally = true
        }
    }

    private func hasSeparateReply(_ session: MxrComposeSession) -> Bool {
        guard kind == "reply" || kind == "reply_all" else { return false }
        guard !session.bodyMarkdown.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !session.frontmatter.attach.isEmpty || !session.frontmatter.bcc.isEmpty else { return false }
        saveError = "Another reply is in Drafts. Check it before retrying. This reply stays on your phone."
        return true
    }

    private func startServerDraft(_ profile: DraftProfile) async throws {
        let session = try await profile.api.startComposeSession(kind: kind, messageID: replyToMessageID, to: to.first)
        guard profile.store != nil, !session.draftId.isEmpty, !session.draftPath.isEmpty else { throw ComposeError.notOnServer }
        guard !hasSeparateReply(session) else { return }
        saveError = nil
        if kind == "reply" || kind == "reply_all" {
            let suggested = DraftReplyRecipients(to: session.frontmatter.to, cc: session.frontmatter.cc)
            if !suggested.matches(to: to, cc: cc),
               approvedReplyList?.matches(to: suggested.to, cc: suggested.cc) != true {
                suggestedRecipients = suggested
                await saveLocally()
                return
            }
        }
        draftPath = session.draftPath
        draftID = session.draftId
        revision = session.revision
        serverAccountID = session.accountId
        if accountID.isEmpty { accountID = session.accountId }
        await saveLocally()
    }

    private func performSave(requireServer: Bool) async {
        guard let profile, let creds = profile.store?.credentials else { return }
        if isEmpty && !hasSavedLocally && !startedFromDraft { return }
        await saveLocally()
        guard profile.store != nil, !creds.isSampleMode, suggestedRecipients == nil else { return }
        if needsAttachmentRestore && requireServer { await restoreMissingAttachments() }
        guard profile.store != nil, !needsAttachmentRestore, !serverDraftChanged else { return }
        do {
            if requireServer && !isServerBacked {
                try await startServerDraft(profile)
            }
            guard profile.store != nil, let draftPath, suggestedRecipients == nil else { return }
            let submitted = contents
            let session = try await profile.api.updateComposeSession(
                draftPath: draftPath,
                accountID: submitted.accountID,
                expectedRevision: revision,
                from: submitted.from,
                to: submitted.to,
                cc: submitted.cc,
                bcc: submitted.bcc,
                subject: submitted.subject,
                body: submitted.body,
                attach: submitted.attachments
            )
            guard profile.store != nil else { return }
            syncedContents = submitted
            revision = session.revision
            if !session.draftPath.isEmpty { self.draftPath = session.draftPath }
            if !session.accountId.isEmpty { self.serverAccountID = session.accountId }
            saveError = submitted == contents ? nil : "The draft changed while saving. Save it again before sending."
            await saveLocally()
        } catch MxrAPIError.serverError(409, "draft_revision_conflict", _) {
            markServerDraftChanged()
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
        guard let profile, let store = profile.store else { return }
        await store.cache.deleteLocalDraft(id: localDraftID, namespace: profile.namespace)
        guard profile.store != nil, !needsAttachmentRestore, !serverDraftChanged else { return }
        if let draftPath, !store.isSampleMode {
            await profile.api.discardComposeSession(draftPath: draftPath, expectedRevision: revision)
        }
        if let draftID, profile.store != nil {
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
        if let serverSaveError { throw ComposeError.rejected(serverSaveError) }
        guard !serverDraftChanged else { throw ComposeError.notOnServer }
        if suggestedRecipients != nil {
            showsRecipientReview = true
            throw ComposeError.rejected("Check the recipients, then tap Send again.")
        }
    }

    func safetyCheck() async throws -> MxrSafetyReport {
        try await saveForSend()
        guard let profile, profile.store != nil, !needsAttachmentRestore, let draftPath else { throw ComposeError.notOnServer }
        return try await profile.api.safetyCheckCompose(draftPath: draftPath, accountID: accountID, expectedRevision: revision)
    }

    func deliver(overrideToken: String?, sendAt: Date?, doneHere: Bool) async throws {
        try await saveForSend()
        guard let profile, let store = profile.store, !needsAttachmentRestore, let draftPath, let draftID else { throw ComposeError.notOnServer }
        let label = subject.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "No subject" : subject
        let localID = localDraftID
        let reopenKind = kind
        let reopenThread = threadID
        let reopenMessage = replyToMessageID

        if overrideToken != nil, sendAt != nil {
            throw ComposeError.overrideNeedsSendNow
        }

        if let sendAt {
            try await profile.api.scheduleSend(draftID: draftID, sendAt: sendAt, expectedRevision: revision, undoWindow: false)
            guard profile.store != nil else { return }
            await store.cache.deleteLocalDraft(id: localID, namespace: profile.namespace)
            guard profile.store != nil else { return }
            store.showToast(UndoToastState(message: "Sends \(MXDate.received(sendAt)): \(label)", glyphName: MXGlyph.calendar.systemName) {
                guard let store = profile.store else { return }
                do {
                    try await profile.api.cancelScheduledSend(draftID: draftID, undoWindow: false)
                    guard profile.store != nil else { return }
                    MXHaptics.shared.undo()
                    store.activeCompose = ComposeTrigger(kind: reopenKind, messageID: reopenMessage, threadID: reopenThread, draftID: draftID)
                } catch {
                    MXHaptics.shared.failure()
                    guard profile.store != nil else { return }
                    store.showToast(UndoToastState(message: "Could not cancel the scheduled send. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
                }
            })
            if doneHere, let reopenThread {
                let known = store.messageIDs(forThread: reopenThread)
                let messageIDs = known.isEmpty ? [reopenMessage].compactMap { $0 } : known
                store.removeThreadsFromMailboxes([reopenThread])
                if !messageIDs.isEmpty {
                    _ = try? await profile.api.mutateArchive(messageIDs: messageIDs)
                }
            }
            await profile.store?.refreshAfterSend(draftID: draftID, threadID: reopenThread)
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

    init(kind: String, message: MxrMessageRow, replyTo: [MxrAddress] = [], ownAddresses: Set<String>) {
        let ownedKeys = Set(
            ownAddresses
                .map { ComposeAddress.bare($0).lowercased() }
                .filter { !$0.isEmpty }
        )
        let senderRaw = message.sender_detail.flatMap { $0.contains("@") ? $0 : nil } ?? message.sender
        let sender = ComposeAddress.bare(senderRaw)
        let originalTo = message.to.map { ComposeAddress.bare($0.email) }
        let originalCc = message.cc.map { ComposeAddress.bare($0.email) }
        let replyToHeader = replyTo.first.map { ComposeAddress.bare($0.email) }

        func distinct(_ addresses: [String], seen: inout Set<String>) -> [String] {
            addresses.filter { address in
                let key = address.lowercased()
                return ComposeAddress.isValid(address) && seen.insert(key).inserted
            }
        }

        if kind == "forward" {
            to = []
            cc = []
        } else {
            let replyAll = kind == "reply_all"
            if !ownedKeys.contains(sender.lowercased()) {
                var toSeen = Set<String>()
                let primaryTarget = replyToHeader.flatMap { ComposeAddress.isValid($0) ? $0 : nil } ?? sender
                let resolvedTo = distinct([primaryTarget], seen: &toSeen)
                let resolvedCc: [String]
                if replyAll {
                    var ccSeen = ownedKeys
                    ccSeen.formUnion(resolvedTo.map { $0.lowercased() })
                    resolvedCc = distinct(originalTo + originalCc, seen: &ccSeen)
                } else {
                    resolvedCc = []
                }
                to = resolvedTo
                cc = resolvedCc
            } else {
                var seenForTo = ownedKeys
                var resolvedTo = distinct(originalTo, seen: &seenForTo)
                if resolvedTo.isEmpty {
                    var seenForCc = ownedKeys
                    resolvedTo = distinct(originalCc, seen: &seenForCc)
                }
                if resolvedTo.isEmpty {
                    var empty = Set<String>()
                    resolvedTo = distinct(originalTo, seen: &empty)
                }
                if resolvedTo.isEmpty {
                    var empty = Set<String>()
                    resolvedTo = distinct([sender], seen: &empty)
                }
                let resolvedCc: [String]
                if replyAll {
                    var ccSeen = ownedKeys
                    ccSeen.formUnion(resolvedTo.map { $0.lowercased() })
                    resolvedCc = distinct(originalCc, seen: &ccSeen)
                } else {
                    resolvedCc = []
                }
                to = resolvedTo
                cc = resolvedCc
            }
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
