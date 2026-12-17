import Foundation
import SwiftUI

enum ComposeError: LocalizedError {
    case notOnServer
    case rejected(String)
    case blocked([String])

    var errorDescription: String? {
        switch self {
        case .notOnServer:
            return "The server is out of reach. The draft is saved on this phone."
        case .rejected(let reason):
            return reason
        case .blocked(let reasons):
            return reasons.isEmpty ? "Safety Check stopped this email." : reasons.joined(separator: " ")
        }
    }
}

@MainActor
final class UndoSendFlag {
    var undone = false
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

    @ObservationIgnored private weak var store: AppStore?
    @ObservationIgnored private var debounceTask: Task<Void, Never>?
    @ObservationIgnored private var saveChain: Task<Void, Never>?
    @ObservationIgnored private var hasSavedLocally = false

    var isServerBacked: Bool { draftPath != nil && draftID != nil }

    var isEmpty: Bool {
        to.isEmpty && cc.isEmpty && bcc.isEmpty
            && subject.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var allRecipients: [String] { to + cc + bcc }

    func start(trigger: ComposeTrigger, store: AppStore) async {
        guard !hasStarted else { return }
        hasStarted = true
        self.store = store
        kind = trigger.kind
        threadID = trigger.threadID
        replyToMessageID = trigger.messageID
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
                return
            }
            let locals = await store.cache.listLocalDrafts(namespace: namespace)
            if let local = locals.first(where: { $0.id == draftID }) {
                apply(local)
            }
            return
        }

        if trigger.kind == "reply" || trigger.kind == "reply_all", let threadID = trigger.threadID,
           let local = await store.cache.loadLocalDraft(forThread: threadID, namespace: namespace) {
            startedFromDraft = true
            apply(local)
            if let initialBody = trigger.initialBody, !initialBody.isEmpty, !body.contains(initialBody) {
                body = initialBody
            }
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
    }

    private func apply(_ session: MxrComposeSession) {
        if !session.accountId.isEmpty { accountID = session.accountId }
        fromAddress = session.frontmatter.from ?? fromAddress
        to = session.frontmatter.to
        cc = session.frontmatter.cc
        bcc = session.frontmatter.bcc
        subject = session.frontmatter.subject
        body = session.bodyMarkdown
        draftPath = session.draftPath.isEmpty ? nil : session.draftPath
        draftID = session.draftId
        revision = session.revision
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
                body: body
            )
            revision = session.revision
            if !session.draftPath.isEmpty { self.draftPath = session.draftPath }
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
        } else if store.undoSendSeconds > 0 {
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
