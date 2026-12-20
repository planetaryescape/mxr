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
              let namespace = store.credentials?.cacheNamespace else { return }
        restoreToken &+= 1
        let token = restoreToken
        isRestoring = true
        defer { if restoreToken == token { isRestoring = false } }
        let saved = await store.cache.loadLocalDraft(forThread: threadID, namespace: namespace)
        guard !Task.isCancelled, saved != nil, model == nil, store.activeCompose == nil,
              store.credentials?.cacheNamespace == namespace else { return }
        start(trigger, store: store)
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
            start(trigger, store: store)
        }
    }

    func save() async {
        guard edited else { return }
        await preparation?.value
        await model?.saveNow()
    }

    func expand(_ trigger: ComposeTrigger) async -> ComposeTrigger {
        await preparation?.value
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

    private func start(_ trigger: ComposeTrigger, store: AppStore) {
        guard let profile = DraftProfile(store: store) else { return }
        let model = ComposeModel(profile: profile)
        self.model = model
        let restoring = text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        preparation = Task {
            await model.start(trigger: trigger, store: store, protectExistingReply: true)
            preparation = nil
            guard model.profile?.store != nil else { return }
            if model.startedFromDraft {
                if restoring && text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    text = model.body
                    restoreRevision &+= 1
                    return
                }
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
