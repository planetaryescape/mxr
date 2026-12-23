import Darwin
import Foundation
import MxrCore
import MxrHTTP
import MxrIPC
import Testing

struct MxrLiveIntegrationTests {
    private static func findMxrBinary() -> String? {
        if let override = ProcessInfo.processInfo.environment["MXR_LIVE_BIN"],
           !override.isEmpty,
           FileManager.default.isExecutableFile(atPath: override) {
            return override
        }
        let repoRoot = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        var candidates = [
            repoRoot.appendingPathComponent("target-cli/debug/mxr").path,
            repoRoot.appendingPathComponent("target-cli/release/mxr").path
        ]
        if let pathEnv = ProcessInfo.processInfo.environment["PATH"] {
            for dir in pathEnv.split(separator: ":") {
                candidates.append(URL(fileURLWithPath: String(dir)).appendingPathComponent("mxr").path)
            }
        }
        candidates.append(contentsOf: [
            "/opt/homebrew/bin/mxr",
            "/usr/local/bin/mxr"
        ])
        return candidates.first { FileManager.default.isExecutableFile(atPath: $0) }
    }

    private static func pickUnusedLoopbackPort() throws -> UInt16 {
        let fd = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw MxrError.transport(message: "Failed to allocate port.") }
        defer { _ = Darwin.close(fd) }
        var addr = sockaddr_in()
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_addr.s_addr = inet_addr("127.0.0.1")
        addr.sin_port = 0
        let bound = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.bind(fd, sockPtr, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bound == 0 else { throw MxrError.transport(message: "Failed to bind ephemeral port.") }
        var assigned = sockaddr_in()
        var len = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &assigned) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.getsockname(fd, sockPtr, &len)
            }
        }
        return UInt16(bigEndian: assigned.sin_port)
    }

    @Test func endToEndIPCAndHTTPOverRealIsolatedDaemon() async throws {
        guard let binary = Self.findMxrBinary() else {
            return
        }

        let root = URL(fileURLWithPath: "/tmp/mxr-swift-live-\(UUID().uuidString.prefix(8))", isDirectory: true)
        let configDir = root.appendingPathComponent("config", isDirectory: true)
        let dataDir = root.appendingPathComponent("data", isDirectory: true)
        let spoolDir = root.appendingPathComponent("spool", isDirectory: true)
        let homeDir = root.appendingPathComponent("home", isDirectory: true)
        let socketPath = root.appendingPathComponent("mxr.sock").path
        let bridgePort = try Self.pickUnusedLoopbackPort()

        let fm = FileManager.default
        for dir in [root, configDir, dataDir, spoolDir, homeDir] {
            try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        defer { try? fm.removeItem(at: root) }

        let configTOML = """
        [general]
        default_account = "fake"

        [bridge]
        enabled = true
        bind = "127.0.0.1"
        port = \(bridgePort)
        auto_local_token = true

        [search.semantic]
        enabled = false
        auto_download_models = false

        [llm]
        enabled = false

        [deliveries]
        enabled = false

        [accounts.fake]
        name = "Swift SDK Test"
        email = "swift-sdk@example.com"

        [accounts.fake.sync]
        type = "fake"

        [accounts.fake.send]
        type = "fake"
        """
        try Data(configTOML.utf8).write(to: configDir.appendingPathComponent("config.toml"))

        var env = ProcessInfo.processInfo.environment.filter { key, _ in
            !key.hasPrefix("MXR_")
                && key != "HOME"
                && key != "XDG_CONFIG_HOME"
                && key != "XDG_DATA_HOME"
                && key != "XDG_CACHE_HOME"
        }
        env["HOME"] = homeDir.path
        env["XDG_CONFIG_HOME"] = homeDir.appendingPathComponent(".config").path
        env["MXR_INSTANCE"] = "swift-live-\(getpid())"
        env["MXR_CONFIG_DIR"] = configDir.path
        env["MXR_DATA_DIR"] = dataDir.path
        env["MXR_FAKE_SPOOL_DIR"] = spoolDir.path
        env["MXR_SOCKET_PATH"] = socketPath
        env["MXR_DAEMON_AUTOSTART"] = "off"
        env["MXR_KEYCHAIN"] = "off"
        env["MXR_ACTIVITY"] = "off"

        let daemon = Process()
        daemon.executableURL = URL(fileURLWithPath: binary)
        daemon.arguments = ["daemon", "--foreground"]
        daemon.environment = env
        let logURL = root.appendingPathComponent("daemon.log")
        fm.createFile(atPath: logURL.path, contents: nil)
        let logHandle = try FileHandle(forWritingTo: logURL)
        daemon.standardOutput = logHandle
        daemon.standardError = logHandle
        try daemon.run()
        defer {
            if daemon.isRunning {
                daemon.terminate()
                daemon.waitUntilExit()
            }
            try? logHandle.close()
        }

        let deadline = Date().addingTimeInterval(20)
        var ipcClient: MxrIPCClient?
        while Date() < deadline {
            if !daemon.isRunning {
                let logs = (try? String(contentsOf: logURL, encoding: .utf8)) ?? ""
                Issue.record("Daemon exited early with code \(daemon.terminationStatus): \(logs)")
                return
            }
            if fm.fileExists(atPath: socketPath),
               let connected = try? await MxrIPCClient.connect(
                   target: .unixSocket(path: socketPath),
                   configuration: MxrIPCConfiguration(clientKind: .cli, requestTimeout: 10, handshakeTimeout: 5)
               ) {
                ipcClient = connected
                break
            }
            try await Task.sleep(for: .milliseconds(150))
        }

        let ipc = try #require(ipcClient)
        defer { Task { await ipc.close() } }

        try await ipc.ping()
        let identity = try await ipc.daemonIdentity()
        #expect(identity.protocol_version >= MxrProtocol.minSupportedVersion)
        let status = try await ipc.status()
        #expect(status.protocol_version >= MxrProtocol.minSupportedVersion)
        let workspace = try await ipc.archiveWorkspace()
        #expect(!workspace.workspace_id.isEmpty)
        #expect(!workspace.recovery_generation.isEmpty)

        let ipcAccounts = try await ipc.listAccounts()
        #expect(ipcAccounts.contains(where: { $0.email == "swift-sdk@example.com" }))
        _ = try await ipc.listEnvelopes(limit: 10, offset: 0, labelRole: "inbox")
        _ = try await ipc.systemMailboxCounts()

        let baseURL = "http://127.0.0.1:\(bridgePort)"
        let http = MxrHTTPClient(configuration: MxrHTTPConfiguration(maxReadRetries: 2, retryBaseDelay: 0.1))

        var health: MxrHealthResponse?
        while Date() < deadline {
            if let response = try? await http.checkHealth(serverURL: baseURL) {
                health = response
                break
            }
            try await Task.sleep(for: .milliseconds(150))
        }
        let resolvedHealth = try #require(health)
        #expect(resolvedHealth.protocol_version >= MxrProtocol.minSupportedVersion)

        let token = try await http.fetchLocalDebugToken(serverURL: baseURL)
        #expect(!token.isEmpty)
        let creds = try await http.authenticate(serverURL: baseURL, accessToken: token, deviceName: "SwiftLiveTest")
        #expect(creds.workspaceIdentity == workspace)

        let httpAccounts = try await http.fetchAccounts()
        #expect(httpAccounts.contains(where: { $0.email == "swift-sdk@example.com" }))

        let changes = try await http.fetchChanges()
        #expect(!changes.boot_id.isEmpty)

        let sse = MxrSSEStream(client: http)
        let sseConnected = Task<Bool, Never> {
            for await event in await sse.events() {
                if event == .connected {
                    return true
                }
            }
            return false
        }
        let connected = await sseConnected.value
        await sse.stop()
        #expect(connected)

        let staleWorkspace = MxrWorkspaceIdentity(workspace_id: "wrong-workspace", recovery_generation: "0")
        let conflictClient = MxrHTTPClient(
            credentials: creds.updatingWorkspace(id: staleWorkspace.workspace_id, generation: staleWorkspace.recovery_generation),
            configuration: MxrHTTPConfiguration(maxReadRetries: 0)
        )
        do {
            _ = try await conflictClient.fetchAccounts()
            Issue.record("Expected HTTP workspace conflict from real daemon bridge")
        } catch let error as MxrError {
            #expect(error.isWorkspaceConflict)
        }
    }
}
