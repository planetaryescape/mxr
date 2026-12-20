import SwiftUI

@MainActor
@Observable
final class MailReplyDraft {
    private(set) var text = ""
    private(set) var model: ComposeModel?
    private var preparation: Task<Void, Never>?
    private var edited = false
    private var tail = ""
    var error: String?

    var isStarting: Bool { preparation != nil }

    var recipientLine: String? {
        guard let recipients = model?.allRecipients, !recipients.isEmpty else { return nil }
        return "To \(recipients.joined(separator: ", "))"
    }

    var status: String? {
        if isStarting { return "Starting the reply." }
        return error ?? model?.saveError
    }

    func restore(_ trigger: ComposeTrigger, store: AppStore) async {
        guard model == nil, store.activeCompose == nil, let threadID = trigger.threadID,
              let namespace = store.credentials?.cacheNamespace else { return }
        let saved = await store.cache.loadLocalDraft(forThread: threadID, namespace: namespace)
        guard !Task.isCancelled, saved != nil, model == nil, store.activeCompose == nil,
              store.credentials?.cacheNamespace == namespace else { return }
        start(trigger, store: store)
        await preparation?.value
    }

    func update(_ value: String, for trigger: ComposeTrigger, store: AppStore) {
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

    private func start(_ trigger: ComposeTrigger, store: AppStore) {
        let model = ComposeModel()
        self.model = model
        let restoring = text.isEmpty
        preparation = Task {
            await model.start(trigger: trigger, store: store)
            preparation = nil
            if model.startedFromDraft {
                if restoring && text.isEmpty {
                    text = model.body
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
