import BackgroundTasks
import Foundation
import os
import Testing
import WebKit
@testable import Mxr

struct BackgroundCallbackSafetyTests {
    @Test func backgroundRefreshHandlerCompletesSafelyOffMainThread() async {
        let results = OSAllocatedUnfairLock(initialState: [Bool]())
        let ranOffMain = OSAllocatedUnfairLock(initialState: false)

        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            DispatchQueue.global(qos: .background).async {
                ranOffMain.withLock { $0 = !Thread.isMainThread }
                MxrBackgroundRefresh.handleRefresh(
                    setExpirationHandler: { _ in },
                    setTaskCompleted: { success in
                        results.withLock { $0.append(success) }
                        continuation.resume()
                    },
                    runner: {
                        true
                    }
                )
            }
        }

        #expect(ranOffMain.withLock { $0 })
        #expect(results.withLock { $0 } == [true])
    }

    @Test func backgroundRefreshExpirationCancelsWorkAndCompletesOnceOffMainThread() async {
        let completions = OSAllocatedUnfairLock(initialState: [Bool]())
        let cancelled = OSAllocatedUnfairLock(initialState: false)
        let expirationBox = OSAllocatedUnfairLock<(@Sendable () -> Void)?>(initialState: nil)
        let workStarted = OSAllocatedUnfairLock<CheckedContinuation<Void, Never>?>(initialState: nil)
        let workFinished = OSAllocatedUnfairLock<CheckedContinuation<Void, Never>?>(initialState: nil)

        await withCheckedContinuation { (started: CheckedContinuation<Void, Never>) in
            workStarted.withLock { $0 = started }
            DispatchQueue.global(qos: .background).async {
                MxrBackgroundRefresh.handleRefresh(
                    setExpirationHandler: { handler in
                        expirationBox.withLock { $0 = handler }
                    },
                    setTaskCompleted: { success in
                        completions.withLock { $0.append(success) }
                    },
                    runner: {
                        workStarted.withLock { c -> CheckedContinuation<Void, Never>? in
                            defer { c = nil }
                            return c
                        }?.resume()
                        while !Task.isCancelled {
                            try? await Task.sleep(for: .milliseconds(10))
                        }
                        cancelled.withLock { $0 = true }
                        workFinished.withLock { c -> CheckedContinuation<Void, Never>? in
                            defer { c = nil }
                            return c
                        }?.resume()
                        return true
                    }
                )
            }
        }

        await withCheckedContinuation { (finished: CheckedContinuation<Void, Never>) in
            workFinished.withLock { $0 = finished }
            DispatchQueue.global(qos: .utility).async {
                let handler = expirationBox.withLock { $0 }
                handler?()
            }
        }

        try? await Task.sleep(for: .milliseconds(30))
        #expect(cancelled.withLock { $0 })
        #expect(completions.withLock { $0 } == [false])
    }

    @Test func backgroundRefreshLaunchHandlerIsNonIsolatedSendable() {
        let handler: @Sendable (BGTask) -> Void = MxrBackgroundRefresh.makeBGTaskLaunchHandler(runner: { true })
        _ = handler
        #expect(MxrBackgroundRefresh.taskIdentifier == "xyz.planetaryescape.Mxr.refresh")
    }

    @Test func hapticsResetHandlerRunsSafelyOffMainThread() async {
        let haptics = await MainActor.run { MXHaptics() }
        let resetHandler = MXHaptics.makeResetHandler(for: haptics)
        let ranOffMain = OSAllocatedUnfairLock(initialState: false)

        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            DispatchQueue.global(qos: .background).async {
                ranOffMain.withLock { $0 = !Thread.isMainThread }
                resetHandler()
                continuation.resume()
            }
        }

        #expect(ranOffMain.withLock { $0 })
    }

    @Test func googleSignInCompletionHandlerRunsSafelyOffMainThread() async {
        let browser = await MainActor.run { GoogleSignInBrowser() }
        let handler = GoogleSignInBrowser.makeCompletionHandler(for: browser, generation: 0)
        let ranOffMain = OSAllocatedUnfairLock(initialState: false)

        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            DispatchQueue.global(qos: .background).async {
                ranOffMain.withLock { $0 = !Thread.isMainThread }
                handler(nil, nil)
                continuation.resume()
            }
        }

        #expect(ranOffMain.withLock { $0 })
    }

    @MainActor
    @Test func cidSchemeHandlerDoesNotCallbackAfterStop() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("mxr-cid-stop-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let cache = MxrCacheStore(directory: dir)
        let imageData = Data([0x89, 0x50, 0x4E, 0x47])
        await cache.cacheInlineImage(imageData, mimeType: "image/png", key: "msg-1::cid:logo@example")

        let handler = MxrCIDSchemeHandler(messageID: "msg-1", apiClient: nil, cache: cache)
        let webView = WKWebView(frame: .zero)
        let url = try #require(URL(string: "mxr-cid://asset/logo@example"))
        let stoppedTask = FakeURLSchemeTask(request: URLRequest(url: url))

        handler.webView(webView, start: stoppedTask)
        handler.webView(webView, stop: stoppedTask)

        try? await Task.sleep(for: .milliseconds(80))
        #expect(stoppedTask.receivedResponses == 0)
        #expect(stoppedTask.receivedData.isEmpty)
        #expect(stoppedTask.didFinishCount == 0)
        #expect(stoppedTask.didFailCount == 0)

        let activeTask = FakeURLSchemeTask(request: URLRequest(url: url))
        handler.webView(webView, start: activeTask)
        for _ in 0..<20 where activeTask.didFinishCount == 0 {
            try? await Task.sleep(for: .milliseconds(20))
        }
        #expect(activeTask.receivedResponses == 1)
        #expect(activeTask.receivedData == imageData)
        #expect(activeTask.didFinishCount == 1)
        #expect(activeTask.didFailCount == 0)
    }
}

private final class FakeURLSchemeTask: NSObject, WKURLSchemeTask {
    let request: URLRequest
    var receivedResponses = 0
    var receivedData = Data()
    var didFinishCount = 0
    var didFailCount = 0

    init(request: URLRequest) {
        self.request = request
    }

    func didReceive(_ response: URLResponse) {
        receivedResponses += 1
    }

    func didReceive(_ data: Data) {
        receivedData.append(data)
    }

    func didFinish() {
        didFinishCount += 1
    }

    func didFailWithError(_ error: any Error) {
        didFailCount += 1
    }
}
