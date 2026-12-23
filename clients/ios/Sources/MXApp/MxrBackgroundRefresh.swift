import BackgroundTasks
import Foundation
import os

enum MxrBackgroundRefresh {
    static let taskIdentifier = "xyz.planetaryescape.Mxr.refresh"

    typealias Runner = @Sendable () async -> Bool

    final class CompletionGate: @unchecked Sendable {
        private let lock = OSAllocatedUnfairLock(initialState: false)
        private let complete: @Sendable (Bool) -> Void

        init(_ complete: @escaping @Sendable (Bool) -> Void) {
            self.complete = complete
        }

        func finish(success: Bool) {
            let shouldFinish = lock.withLock { finished -> Bool in
                if finished { return false }
                finished = true
                return true
            }
            if shouldFinish {
                complete(success)
            }
        }
    }

    private final class CancellationBox: @unchecked Sendable {
        private struct State {
            var cancelled = false
            var task: Task<Void, Never>?
        }

        private let lock = OSAllocatedUnfairLock(initialState: State())

        func attach(_ task: Task<Void, Never>) {
            let shouldCancel = lock.withLock { state -> Bool in
                state.task = task
                return state.cancelled
            }
            if shouldCancel {
                task.cancel()
            }
        }

        func cancel() {
            let task = lock.withLock { state -> Task<Void, Never>? in
                state.cancelled = true
                return state.task
            }
            task?.cancel()
        }
    }

    private final class UncheckedTaskBox: @unchecked Sendable {
        let task: BGAppRefreshTask

        init(_ task: BGAppRefreshTask) {
            self.task = task
        }
    }

    private static let registrationLock = OSAllocatedUnfairLock(initialState: false)

    static func register(runner: @escaping Runner = performDefaultRefresh) {
        let shouldRegister = registrationLock.withLock { registered -> Bool in
            if registered { return false }
            registered = true
            return true
        }
        guard shouldRegister else { return }
        BGTaskScheduler.shared.register(
            forTaskWithIdentifier: taskIdentifier,
            using: nil,
            launchHandler: makeBGTaskLaunchHandler(runner: runner)
        )
    }

    static func makeBGTaskLaunchHandler(
        runner: @escaping Runner = performDefaultRefresh
    ) -> @Sendable (BGTask) -> Void {
        { task in
            guard let refreshTask = task as? BGAppRefreshTask else {
                task.setTaskCompleted(success: false)
                return
            }
            let box = UncheckedTaskBox(refreshTask)
            handleRefresh(
                setExpirationHandler: { handler in
                    box.task.expirationHandler = handler
                },
                setTaskCompleted: { success in
                    box.task.setTaskCompleted(success: success)
                },
                runner: runner
            )
        }
    }

    static func handleRefresh(
        setExpirationHandler: (@escaping @Sendable () -> Void) -> Void,
        setTaskCompleted: @escaping @Sendable (Bool) -> Void,
        runner: @escaping Runner
    ) {
        let gate = CompletionGate(setTaskCompleted)
        let cancellation = CancellationBox()
        let expiration: @Sendable () -> Void = {
            cancellation.cancel()
            gate.finish(success: false)
        }
        setExpirationHandler(expiration)
        let work = Task {
            let ok = await runner()
            gate.finish(success: ok && !Task.isCancelled)
        }
        cancellation.attach(work)
    }

    static func performDefaultRefresh() async -> Bool {
        guard let creds = KeychainStore().load(), !creds.isSampleMode else {
            return true
        }
        let prefs = await MXNotificationManager.shared.preferences
        let client = MxrAPIClient(credentials: creds)
        async let nowTask = try? client.fetchNow()
        async let codesTask = (try? client.fetchCodes()) ?? []
        async let messagesTask: MxrMessagesData? = prefs.peopleEnabled ? (try? client.fetchMessages()) : nil
        async let updatesTask: MxrUpdatesDigestData? = prefs.updatesEnabled ? (try? client.fetchUpdates()) : nil
        async let readingTask: MxrReadingEditionData? = prefs.readingEnabled ? (try? client.fetchReading()) : nil
        async let inboxTask: MxrMailboxResponse? = prefs.otherMailEnabled ? (try? client.fetchMailbox(lensKind: "inbox", limit: 30)) : nil
        if let now = await nowTask {
            let codes = await codesTask
            let messages = await messagesTask
            let updates = await updatesTask
            let reading = await readingTask
            let inboxRows = (await inboxTask)?.mailbox.groups.flatMap(\.rows) ?? []
            guard !Task.isCancelled else { return false }
            await MXNotificationManager.shared.processBackgroundNow(
                now,
                codes: codes,
                messages: messages,
                updates: updates,
                reading: reading,
                inboxRows: inboxRows
            )
        }
        return !Task.isCancelled
    }
}
