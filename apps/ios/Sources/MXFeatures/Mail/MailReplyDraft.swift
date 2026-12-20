import SwiftUI

@MainActor
@Observable
final class MailReplyDraft: Hashable {
    nonisolated static func == (lhs: MailReplyDraft, rhs: MailReplyDraft) -> Bool { lhs === rhs }
    nonisolated func hash(into hasher: inout Hasher) { hasher.combine(ObjectIdentifier(self)) }

    private(set) var text = ""
    private(set) var model: ComposeModel?
    private(set) var restoreRevision = 0
    private(set) var isRestoring = false
    private var restoreToken = 0
    private var preparation: Task<Void, Never>?
    private var edited = false
    private var tail = ""
    var error: String?

    var isStarting: Bool { preparation != nil }

    var status: String? {
        if isStarting { return "Starting the reply." }
        return error ?? model?.saveError
    }

    func restore(_ trigger: ComposeTrigger, store: AppStore) async {
        guard model == nil, store.activeCompose == nil, let threadID = trigger.threadID,
              let session = store.credentials, !store.isSigningOut else { return }
        restoreToken &+= 1
        let token = restoreToken
        isRestoring = true
        defer { if restoreToken == token { isRestoring = false } }
        await store.syncClientCredentials()
        guard !Task.isCancelled, token == restoreToken, let profile = DraftProfile(store: store),
              profile.isSameSession(as: session) else { return }
        let saved = await store.cache.loadLocalDraft(forThread: threadID, namespace: profile.namespace)
        guard !Task.isCancelled, token == restoreToken, saved != nil, model == nil, store.activeCompose == nil,
              profile.store === store else { return }
        start(trigger, store: store, profile: profile)
        await preparation?.value
    }

    func update(_ value: String, for trigger: ComposeTrigger, store: AppStore) {
        guard !isRestoring else { return }
        edited = true
        text = value
        error = nil
        if let model {
            if !isStarting { write(to: model) }
        } else if !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            guard let profile = DraftProfile(store: store) else {
                error = "The connected mailbox changed. Copy your reply before leaving."
                return
            }
            start(trigger, store: store, profile: profile)
        }
    }

    func save() async {
        guard edited else { return }
        await preparation?.value
        await model?.saveNow()
    }

    func expand(_ trigger: ComposeTrigger, store: AppStore) async -> ComposeTrigger? {
        guard let profile = model?.profile ?? DraftProfile(store: store) else { return nil }
        await preparation?.value
        guard profile.store === store else { return nil }
        var expanded = trigger
        expanded.inlineReply = self
        return expanded
    }

    func returnFromComposer(_ draft: ComposeModel?) {
        model = draft
        text = draft?.body ?? ""
        tail = ""
        edited = false
        error = nil
        if let draft {
            draft.startedFromDraft = true
            restoreRevision &+= 1
        }
    }

    private func start(_ trigger: ComposeTrigger, store: AppStore, profile: DraftProfile) {
        let model = ComposeModel(profile: profile)
        self.model = model
        preparation = Task {
            await model.start(trigger: trigger, store: store, protectExistingReply: true)
            preparation = nil
            guard model.profile?.store != nil else { return }
            if model.startedFromDraft {
                restoreRevision &+= 1
                if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    text = model.body
                    edited = false
                    return
                }
                if !model.body.isEmpty { text = model.body + "\n\n" + text }
            } else {
                tail = String(model.body.drop(while: \.isNewline))
            }
            write(to: model)
        }
    }

    private func write(to model: ComposeModel) {
        model.body = tail.isEmpty || text.isEmpty ? text : text + "\n\n" + tail
        model.scheduleSave()
    }
}
