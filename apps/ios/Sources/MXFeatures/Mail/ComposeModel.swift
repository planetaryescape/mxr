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
final class UndoSendFlag {
    var undone = false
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
    var saveError: String?
    var startedFromDraft = false
    var attachments: [ComposeAttachment] = []

    @ObservationIgnored private weak var store: AppStore?
    @ObservationIgnored private var debounceTask: Task<Void, Never>?
    @ObservationIgnored private var saveChain: Task<Void, Never>?
    @ObservationIgnored private var startTask: Task<Void, Never>?
    @ObservationIgnored private var serverAccountID: String?
    @ObservationIgnored private var sharedPayloadID: String?
    @ObservationIgnored private var hasSavedLocally = false

    var isServerBacked: Bool { draftPath != nil && draftID != nil }

    var isEmpty: Bool {
        attachments.isEmpty && to.isEmpty && cc.isEmpty && bcc.isEmpty
            && subject.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var allRecipients: [String] { to + cc + bcc }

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
        guard let store, let creds = store.credentials else {
            setAttachment(id, state: .failed("Not signed in."))
            return
        }
        if creds.isSampleMode {
            setAttachment(id, state: .uploaded(path: "sample:\(item.name)", sizeBytes: item.size), dropData: true)
            return
        }
        if draftPath == nil || draftID == nil {
            if let session = try? await store.api.startComposeSession(
                kind: kind,
                messageID: replyToMessageID,
                to: to.first
            ) {
                let previousLocalID = localDraftID
                draftPath = session.draftPath.isEmpty ? nil : session.draftPath
                draftID = session.draftId
                localDraftID = session.draftId
                revision = session.revision
                serverAccountID = session.accountId
                if !session.accountId.isEmpty && accountID.isEmpty {
                    accountID = session.accountId
                }
                if previousLocalID != localDraftID {
                    await store.cache.deleteLocalDraft(id: previousLocalID)
                }
                await performSave()
            }
        }
        guard let draftPath, let draftID else {
            setAttachment(id, state: .failed("This draft is only on this phone. Attachments upload once the server has it."))
            return
        }
        if let serverAccountID, !serverAccountID.isEmpty, serverAccountID != accountID {
            await performSave()
        }
        let uploadAccountID = serverAccountID?.isEmpty == false ? serverAccountID! : accountID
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

    func start(trigger: ComposeTrigger, store: AppStore) async {
        guard !hasStarted else { return }
        hasStarted = true
        self.store = store
        let task = Task { @MainActor [weak self] in
            guard let self else { return }
            await self.performStart(trigger: trigger, store: store)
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

    private func performStart(trigger: ComposeTrigger, store: AppStore) async {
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
            if !creds.isSampleMode, let session = try? await store.api.restoreComposeSession(draftID: draftID) {
                apply(session)
                localDraftID = session.draftId
                enqueueInitialAttachments(trigger.initialAttachments)
                return
            }
            let locals = await store.cache.listLocalDrafts(namespace: namespace)
            if let local = locals.first(where: { $0.id == draftID }) {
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
            if let initialBody = trigger.initialBody, !initialBody.isEmpty, !body.contains(initialBody) {
                body = initialBody
            }
            enqueueInitialAttachments(trigger.initialAttachments)
            return
        }

        if !creds.isSampleMode {
            do {
                let session = try await store.api.startComposeSession(kind: trigger.kind, messageID: trigger.messageID, to: trigger.initialTo)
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
        if !session.frontmatter.attach.isEmpty {
            attachments = session.frontmatter.attach.map { ref in
                let displayName = ref.split(separator: "/").last.map(String.init) ?? ref
                return ComposeAttachment(
                    name: displayName,
                    mimeType: "application/octet-stream",
                    size: 0,
                    state: .uploaded(path: ref, sizeBytes: 0),
                    data: nil
                )
            }
        }
        if let sessionKind = session.kind, !sessionKind.isEmpty { kind = sessionKind }
    }

    private func apply(_ local: LocalDraftRecord) {
        localDraftID = local.id
        hasSavedLocally = true
        if !local.accountID.isEmpty { accountID = local.accountID }
        fromAddress = store?.account(for: accountID)?.email ?? fromAddress
        threadID = local.threadID ?? threadID
        replyToMessageID = local.replyToMessageID ?? replyToMessageID
        to = local.to
        cc = local.cc
        bcc = local.bcc
        subject = local.subject
        body = local.bodyMarkdown
        draftPath = local.serverDraftPath
        revision = local.serverRevision
        draftID = local.serverDraftPath == nil ? nil : local.id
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

    func saveNow() async {
        debounceTask?.cancel()
        let previous = saveChain
        let task = Task { [weak self] in
            await previous?.value
            await self?.performSave()
        }
        saveChain = task
        await task.value
    }

    private func performSave() async {
        guard let store, let creds = store.credentials else { return }
        if isEmpty && !hasSavedLocally && !startedFromDraft { return }
        let record = LocalDraftRecord(
            id: localDraftID,
            namespace: creds.cacheNamespace,
            accountID: accountID,
            threadID: threadID,
            replyToMessageID: replyToMessageID,
            to: to,
            cc: cc,
            bcc: bcc,
            subject: subject,
            bodyMarkdown: body,
            serverDraftPath: draftPath,
            serverRevision: revision
        )
        await store.cache.saveLocalDraft(record)
        hasSavedLocally = true
        guard !creds.isSampleMode, let draftPath else { return }
        do {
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
            let refreshed = LocalDraftRecord(
                id: localDraftID,
                namespace: creds.cacheNamespace,
                accountID: accountID,
                threadID: threadID,
                replyToMessageID: replyToMessageID,
                to: to,
                cc: cc,
                bcc: bcc,
                subject: subject,
                bodyMarkdown: body,
                serverDraftPath: self.draftPath,
                serverRevision: revision
            )
            await store.cache.saveLocalDraft(refreshed)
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

    func safetyCheck() async throws -> MxrSafetyReport {
        await saveNow()
        guard let store, let draftPath else { throw ComposeError.notOnServer }
        return try await store.api.safetyCheckCompose(draftPath: draftPath, accountID: accountID, expectedRevision: revision)
    }

    func deliver(overrideToken: String?, sendAt: Date?, doneHere: Bool) async throws {
        await saveNow()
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
        } else if store.undoSendSeconds > 0 && overrideToken == nil {
            let seconds = store.undoSendSeconds
            try await store.api.scheduleSend(
                draftID: draftID,
                sendAt: Date().addingTimeInterval(TimeInterval(seconds)),
                expectedRevision: revision,
                undoWindow: true
            )
            await store.cache.deleteLocalDraft(id: localID)
            let flag = UndoSendFlag()
            store.showToast(UndoToastState(
                message: "Sending in \(seconds)s",
                glyphName: MXGlyph.send.systemName,
                duration: TimeInterval(seconds),
                isUndoSendCountdown: true
            ) { [weak store] in
                guard let store else { return }
                flag.undone = true
                do {
                    try await store.api.cancelScheduledSend(draftID: draftID, undoWindow: true)
                    MXHaptics.shared.undo()
                    store.activeCompose = ComposeTrigger(kind: reopenKind, messageID: reopenMessage, threadID: reopenThread, draftID: draftID)
                } catch {
                    MXHaptics.shared.failure()
                    store.showToast(UndoToastState(message: "Too late to undo. \(label) was sent.", glyphName: MXGlyph.send.systemName, canUndo: false))
                }
            })
            Task { [weak store] in
                try? await Task.sleep(for: .seconds(TimeInterval(seconds) + 2))
                guard let store, !flag.undone else { return }
                store.drafts.removeAll { $0.id == draftID }
            }
        } else {
            let response = try await store.api.sendComposeSession(
                draftPath: draftPath,
                accountID: accountID,
                expectedRevision: revision,
                operationID: UUID().uuidString,
                overrideSafetyToken: overrideToken
            )
            guard response.ok else {
                throw ComposeError.rejected(response.state.map { "The server did not send it: \($0)." } ?? "The server did not send it.")
            }
            await store.cache.deleteLocalDraft(id: localID)
            store.drafts.removeAll { $0.id == draftID }
            store.showToast(UndoToastState(message: "Sent: \(label)", glyphName: MXGlyph.send.systemName, canUndo: false))
        }

        if doneHere, let reopenThread {
            let known = store.messageIDs(forThread: reopenThread)
            let messageIDs = known.isEmpty ? [reopenMessage].compactMap { $0 } : known
            store.removeThreadsFromMailboxes([reopenThread])
            if !messageIDs.isEmpty {
                _ = try? await store.api.mutateArchive(messageIDs: messageIDs)
            }
        }
    }
}

enum ComposeAddress {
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
        func keep(_ list: [String]) -> [String] {
            list.filter { address in
                let key = address.lowercased()
                return ComposeAddress.isValid(address) && !ownAddresses.contains(key) && seen.insert(key).inserted
            }
        }
        switch kind {
        case "forward":
            to = []
            cc = []
        case "reply_all":
            to = keep(fromMe ? recipients : [sender])
            cc = keep((fromMe ? [] : recipients) + copied)
        default:
            to = keep(fromMe ? recipients : [sender])
            cc = []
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
