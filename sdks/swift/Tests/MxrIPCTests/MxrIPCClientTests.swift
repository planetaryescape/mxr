import Darwin
import Dispatch
import Foundation
import MxrCore
import MxrIPC
import os
import Testing

private final class MockUnixDaemonServer: @unchecked Sendable {
    typealias Handler = @Sendable (MxrIPCMessage, @escaping @Sendable (MxrIPCMessage) throws -> Void) throws -> Void

    let socketPath: String
    private let listenFD: Int32
    private let stopped = OSAllocatedUnfairLock(initialState: false)
    private let queue = DispatchQueue(label: "xyz.planetaryescape.mxr.test.unixserver", attributes: .concurrent)

    init(socketPath: String, handler: @escaping Handler) throws {
        self.socketPath = socketPath
        _ = Darwin.unlink(socketPath)
        let fd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else {
            throw MxrError.transport(message: "Failed to create mock UDS server socket.")
        }
        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let pathBytes = Array(socketPath.utf8)
        withUnsafeMutableBytes(of: &addr.sun_path) { raw in
            raw.initializeMemory(as: UInt8.self, repeating: 0)
            for (index, byte) in pathBytes.enumerated() {
                raw[index] = byte
            }
        }
        let addrLen = socklen_t(MemoryLayout.offset(of: \sockaddr_un.sun_path)! + pathBytes.count + 1)
        let bound = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.bind(fd, sockPtr, addrLen)
            }
        }
        guard bound == 0, Darwin.listen(fd, 8) == 0 else {
            _ = Darwin.close(fd)
            throw MxrError.transport(message: "Failed to bind/listen on \(socketPath).")
        }
        self.listenFD = fd
        startAcceptLoop(handler: handler)
    }

    deinit {
        stop()
    }

    func stop() {
        let shouldClose = stopped.withLock { flag -> Bool in
            if flag { return false }
            flag = true
            return true
        }
        guard shouldClose else { return }
        _ = Darwin.shutdown(listenFD, SHUT_RDWR)
        _ = Darwin.close(listenFD)
        _ = Darwin.unlink(socketPath)
    }

    private func startAcceptLoop(handler: @escaping Handler) {
        queue.async { [weak self] in
            guard let self else { return }
            while !self.stopped.withLock({ $0 }) {
                let clientFD = Darwin.accept(self.listenFD, nil, nil)
                if clientFD < 0 {
                    break
                }
                self.queue.async {
                    self.serveClient(fd: clientFD, handler: handler)
                }
            }
        }
    }

    private func serveClient(fd: Int32, handler: @escaping Handler) {
        defer { _ = Darwin.close(fd) }
        var noSigPipe: Int32 = 1
        _ = Darwin.setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
        let decoder = MxrJSON.makeDecoder()
        let encoder = MxrJSON.makeEncoder()
        let writeLock = NSLock()

        let sendReply: @Sendable (MxrIPCMessage) throws -> Void = { message in
            let payload = try encoder.encode(message)
            let frame = try MxrIPCFraming.encodeFrame(payload)
            writeLock.lock()
            defer { writeLock.unlock() }
            try frame.withUnsafeBytes { raw in
                guard let base = raw.baseAddress else { return }
                var written = 0
                while written < raw.count {
                    let count = Darwin.write(fd, base.advanced(by: written), raw.count - written)
                    if count <= 0 { throw MxrError.transport(message: "mock write failed") }
                    written += count
                }
            }
        }

        while !stopped.withLock({ $0 }) {
            guard let header = Self.readExact(fd: fd, count: 4),
                  let length = try? MxrIPCFraming.decodeLengthHeader(header),
                  let payload = Self.readExact(fd: fd, count: length),
                  let message = try? decoder.decode(MxrIPCMessage.self, from: payload) else {
                break
            }
            do {
                try handler(message, sendReply)
            } catch {
                break
            }
        }
    }

    private static func readExact(fd: Int32, count: Int) -> Data? {
        var data = Data(count: count)
        var offset = 0
        let ok = data.withUnsafeMutableBytes { raw -> Bool in
            guard let base = raw.baseAddress else { return false }
            while offset < count {
                let read = Darwin.read(fd, base.advanced(by: offset), count - offset)
                if read <= 0 { return false }
                offset += read
            }
            return true
        }
        return ok ? data : nil
    }
}

struct MxrIPCClientTests {
    private func shortSocketPath(_ prefix: String) -> String {
        "/tmp/\(prefix)-\(UUID().uuidString.prefix(8)).sock"
    }

    @Test func unixSocketHandshakeDemuxesResponsesAndLiveEvents() async throws {
        let socketPath = shortSocketPath("mxr-ipc")
        let declared = OSAllocatedUnfairLock(initialState: false)
        let workspace = MxrWorkspaceIdentity(workspace_id: "ws-ipc", recovery_generation: "gen-1")

        let server = try MockUnixDaemonServer(socketPath: socketPath) { message, send in
            guard case .request(let request) = message.payload else { return }
            switch request {
            case .declareClient(let kind, let version):
                #expect(kind == .human)
                #expect(version == MxrProtocol.currentVersion)
                #expect(message.id == 0)
                declared.withLock { $0 = true }
                try send(MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.ack))))
            case .getDaemonIdentity:
                #expect(declared.withLock { $0 })
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.ok(.daemonIdentity(MxrIPCDaemonIdentity(
                        protocol_version: MxrProtocol.currentVersion,
                        daemon_version: "0.6.365",
                        daemon_build_id: "test-build",
                        daemon_pid: 1234
                    ))))
                ))
            case .getArchiveWorkspace:
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.ok(.archiveWorkspace(workspace)))
                ))
            case .ping:
                try send(MxrIPCMessage(
                    id: 0,
                    source: .daemon,
                    payload: .event(MxrLiveEvent(event: "MailChanged"))
                ))
                try send(MxrIPCMessage(
                    id: 0,
                    source: .daemon,
                    payload: .event(MxrLiveEvent(event: "EventsLagged", skipped: 3))
                ))
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.ok(.pong))
                ))
            case .listAccounts:
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.ok(.accounts([
                        MxrIPCAccountSummary(
                            account_id: "acc-1",
                            key: "fake",
                            name: "Fake",
                            email: "fake@example.com",
                            provider_kind: "fake",
                            enabled: true,
                            is_default: true
                        )
                    ])))
                ))
            default:
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.error(message: "unhandled", kind: .unsupported, code: "unsupported", retryable: false, details: nil))
                ))
            }
        }
        defer { server.stop() }

        let client = try await MxrIPCClient.connect(target: .unixSocket(path: socketPath))
        defer { Task { await client.close() } }

        #expect(await client.daemonProtocolVersion == MxrProtocol.currentVersion)
        #expect(client.workspaceTracker.current == workspace)

        let stream = await client.events()
        let collectTask = Task<[MxrStreamEvent], Never> {
            var collected: [MxrStreamEvent] = []
            for await item in stream {
                collected.append(item)
                if collected.count == 2 { break }
            }
            return collected
        }

        try await client.ping()
        let accounts = try await client.listAccounts()
        #expect(accounts.count == 1)
        #expect(accounts.first?.email == "fake@example.com")

        let events = await collectTask.value
        #expect(events.contains(where: {
            if case .event(_, let event) = $0 { return event.event == "MailChanged" }
            return false
        }))
        #expect(events.contains(.lagged(skipped: 3)))
    }

    @Test func rejectsIncompatibleDaemonProtocolVersion() async throws {
        let socketPath = shortSocketPath("mxr-old")
        let server = try MockUnixDaemonServer(socketPath: socketPath) { message, send in
            guard case .request(let request) = message.payload else { return }
            switch request {
            case .declareClient:
                try send(MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.ack))))
            case .getDaemonIdentity:
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.ok(.daemonIdentity(MxrIPCDaemonIdentity(
                        protocol_version: 30,
                        daemon_version: "0.4.0",
                        daemon_build_id: "old",
                        daemon_pid: 99
                    ))))
                ))
            default:
                break
            }
        }
        defer { server.stop() }

        await #expect(throws: MxrError.protocolMismatch(serverVersion: 30, requiredMin: MxrProtocol.minSupportedVersion)) {
            _ = try await MxrIPCClient.connect(target: .unixSocket(path: socketPath))
        }
    }

    @Test func detectsSelectionChangedWhenSavedGenerationAdvances() async throws {
        let socketPath = shortSocketPath("mxr-sel")
        let stateFile = FileManager.default.temporaryDirectory
            .appendingPathComponent("mxr-sel-\(UUID().uuidString).json")
        try Data("{\"generation\":1,\"selected\":null}".utf8).write(to: stateFile)
        defer { try? FileManager.default.removeItem(at: stateFile) }

        let server = try MockUnixDaemonServer(socketPath: socketPath) { message, send in
            guard case .request(let request) = message.payload else { return }
            switch request {
            case .declareClient:
                try send(MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.ack))))
            case .getDaemonIdentity:
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.ok(.daemonIdentity(MxrIPCDaemonIdentity(
                        protocol_version: MxrProtocol.currentVersion,
                        daemon_version: "0.6.365",
                        daemon_build_id: "b",
                        daemon_pid: 10
                    ))))
                ))
            case .getArchiveWorkspace:
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.ok(.archiveWorkspace(MxrWorkspaceIdentity(workspace_id: "w1", recovery_generation: "g1"))))
                ))
            case .ping:
                try send(MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.pong))))
            default:
                break
            }
        }
        defer { server.stop() }

        let client = try await MxrIPCClient.connect(
            target: .unixSocket(
                path: socketPath,
                selectionStatePath: stateFile.path,
                selectionGeneration: 1
            )
        )
        try await client.ping()

        let stream = await client.events()
        let eventTask = Task<Bool, Never> {
            for await item in stream {
                if item == .selectionChanged { return true }
            }
            return false
        }

        try Data("{\"generation\":2,\"selected\":null}".utf8).write(to: stateFile)

        do {
            try await client.ping()
            Issue.record("Expected selectionChanged error")
        } catch let error as MxrError {
            if case .selectionChanged = error {
                #expect(true)
            } else {
                Issue.record("Unexpected error: \(error)")
            }
        }
        #expect(await eventTask.value)
    }

    @Test func forwardsExpectedWorkspaceAndMapsWorkspaceConflict() async throws {
        let socketPath = shortSocketPath("mxr-ws")
        let server = try MockUnixDaemonServer(socketPath: socketPath) { message, send in
            guard case .request(let request) = message.payload else { return }
            switch request {
            case .declareClient:
                try send(MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(.ack))))
            case .getDaemonIdentity:
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.ok(.daemonIdentity(MxrIPCDaemonIdentity(
                        protocol_version: MxrProtocol.currentVersion,
                        daemon_version: "0.6.365",
                        daemon_build_id: "b",
                        daemon_pid: 10
                    ))))
                ))
            case .getArchiveWorkspace:
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.ok(.archiveWorkspace(MxrWorkspaceIdentity(workspace_id: "ws-1", recovery_generation: "1"))))
                ))
            case .ping:
                #expect(message.expected_workspace == MxrWorkspaceIdentity(workspace_id: "ws-stale", recovery_generation: "0"))
                try send(MxrIPCMessage(
                    id: message.id,
                    source: .daemon,
                    payload: .response(.error(
                        message: "workspace changed",
                        kind: .invalidRequest,
                        code: "workspace_conflict",
                        retryable: false,
                        details: nil
                    ))
                ))
            default:
                break
            }
        }
        defer { server.stop() }

        let client = try await MxrIPCClient.connect(target: .unixSocket(path: socketPath))
        defer { Task { await client.close() } }

        do {
            _ = try await client.call(
                .ping,
                expectedWorkspace: MxrWorkspaceIdentity(workspace_id: "ws-stale", recovery_generation: "0")
            )
            Issue.record("Expected workspace conflict")
        } catch let error as MxrError {
            #expect(error.isWorkspaceConflict)
        }
    }
}
