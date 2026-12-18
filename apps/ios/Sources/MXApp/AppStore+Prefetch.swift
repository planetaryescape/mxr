import Foundation

struct PrefetchTarget: Equatable, Sendable {
    let threadID: String
    let latest: Date?
}

extension AppStore {
    nonisolated static let prefetchLimit = 50

    nonisolated static func prefetchTargets(now: MxrNowData?, messages: MxrMessagesData?, todos: MxrTodoRunwayData?, limit: Int = prefetchLimit) -> [PrefetchTarget] {
        var candidates: [PrefetchTarget] = []
        for item in now?.people.rows ?? [] {
            candidates.append(PrefetchTarget(threadID: item.row.thread_id, latest: item.row.since))
        }
        for item in now?.due_soon.todos ?? [] {
            if let threadID = item.todo.thread_id {
                candidates.append(PrefetchTarget(threadID: threadID, latest: item.todo.source_date))
            }
        }
        if let messages {
            for row in messages.your_turn + messages.pinned + messages.recent {
                if let topic = row.topics.first {
                    candidates.append(PrefetchTarget(threadID: topic.thread_id, latest: topic.last_at))
                }
            }
        }
        if let todos {
            for todo in todos.now + todos.coming_up.flatMap(\.todos) + todos.later {
                if let threadID = todo.thread_id {
                    candidates.append(PrefetchTarget(threadID: threadID, latest: todo.source_date))
                }
            }
        }
        var seen = Set<String>()
        return Array(candidates.filter { !$0.threadID.isEmpty && seen.insert($0.threadID).inserted }.prefix(limit))
    }

    func schedulePrefetch() {
        guard prefetchTask == nil, networkPath.isUnmetered,
              let creds = credentials, !creds.isSampleMode else { return }
        let targets = Self.prefetchTargets(now: nowData, messages: messagesData, todos: todosData)
        guard !targets.isEmpty else { return }
        let namespace = creds.cacheNamespace
        prefetchTask = Task { [weak self] in
            await self?.prefetch(targets, namespace: namespace)
            self?.prefetchTask = nil
        }
    }

    private func prefetch(_ targets: [PrefetchTarget], namespace: String) async {
        for target in targets {
            guard !Task.isCancelled, networkPath.isUnmetered,
                  credentials?.cacheNamespace == namespace else { return }
            let key = "thread:\(target.threadID)"
            if let saved = await cache.snapshotUpdatedAt(key: key, namespace: namespace),
               target.latest.map({ saved >= $0 }) ?? true {
                continue
            }
            guard let thread = try? await api.fetchThread(threadID: target.threadID) else { continue }
            guard !Task.isCancelled, credentials?.cacheNamespace == namespace else { return }
            await cache.saveSnapshot(thread, key: key, namespace: namespace)
        }
    }
}
