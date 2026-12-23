import Foundation
import MxrCore
import MxrIPC
import Testing

struct MxrDaemonDiscoveryTests {
    @Test func resolvesPrecedenceAcrossEnvVarsAndConnectionState() throws {
        let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("mxr-disc-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let configDir = tempDir.appendingPathComponent("config", isDirectory: true)
        try FileManager.default.createDirectory(at: configDir, withIntermediateDirectories: true)

        let byDaemonAddr = try MxrDaemonDiscovery.resolve(
            environment: [
                "MXR_DAEMON_ADDR": "unix:///tmp/custom-addr.sock",
                "MXR_SOCKET_PATH": "/tmp/ignored.sock",
                "MXR_SOCKET": "/tmp/also-ignored.sock"
            ],
            homeDirectory: tempDir
        )
        #expect(byDaemonAddr == .unixSocket(path: "/tmp/custom-addr.sock"))

        let bySocketPath = try MxrDaemonDiscovery.resolve(
            environment: [
                "MXR_CONFIG_DIR": configDir.path,
                "MXR_SOCKET_PATH": "/tmp/socket-path.sock",
                "MXR_SOCKET": "/tmp/legacy-socket.sock"
            ],
            homeDirectory: tempDir
        )
        if case .unixSocket(let path, let statePath, let generation, _) = bySocketPath {
            #expect(path == "/tmp/socket-path.sock")
            #expect(statePath == configDir.appendingPathComponent("client-connection.json").path)
            #expect(generation == 0)
        } else {
            Issue.record("Expected unixSocket target, got \(bySocketPath)")
        }

        let bySocketEnv = try MxrDaemonDiscovery.resolve(
            environment: [
                "MXR_CONFIG_DIR": configDir.path,
                "MXR_SOCKET": "/tmp/socket-only.sock"
            ],
            homeDirectory: tempDir
        )
        if case .unixSocket(let path, let statePath, let generation, _) = bySocketEnv {
            #expect(path == "/tmp/socket-only.sock")
            #expect(statePath == configDir.appendingPathComponent("client-connection.json").path)
            #expect(generation == 0)
        } else {
            Issue.record("Expected unixSocket target, got \(bySocketEnv)")
        }

        let defaultTarget = try MxrDaemonDiscovery.resolve(
            environment: [
                "MXR_INSTANCE": "mxr-test",
                "MXR_CONFIG_DIR": configDir.path
            ],
            homeDirectory: tempDir
        )
        if case .unixSocket(let path, let statePath, let generation, _) = defaultTarget {
            #expect(path.hasSuffix("/mxr-test/mxr.sock"))
            #expect(statePath == configDir.appendingPathComponent("client-connection.json").path)
            #expect(generation == 0)
        } else {
            Issue.record("Expected unixSocket default target, got \(defaultTarget)")
        }

        let stateURL = configDir.appendingPathComponent("client-connection.json")
        let savedJSON = """
        {
          "generation": 4,
          "selected": {
            "capabilities": ["mail_read", "mail_triage"],
            "origin": "https://mail.example.com",
            "client_id": "mac-1",
            "host_id": "host-1",
            "workspace_id": "ws-remote",
            "recovery_generation": "gen-7",
            "mail_secret": "\(String(repeating: "a", count: 64))",
            "cleanup_secret": "\(String(repeating: "b", count: 64))"
          }
        }
        """
        try Data(savedJSON.utf8).write(to: stateURL)

        let remoteTarget = try MxrDaemonDiscovery.resolve(
            environment: [
                "MXR_CONFIG_DIR": configDir.path,
                "MXR_SOCKET_PATH": "/tmp/socket-path.sock"
            ],
            homeDirectory: tempDir
        )
        if case .pairedRemote(let origin, let clientID, _, let ws, _, let statePath, let generation, _) = remoteTarget {
            #expect(origin == "https://mail.example.com")
            #expect(clientID == "mac-1")
            #expect(ws == MxrWorkspaceIdentity(workspace_id: "ws-remote", recovery_generation: "gen-7"))
            #expect(statePath == stateURL.path)
            #expect(generation == 4)
        } else {
            Issue.record("Expected pairedRemote target, got \(remoteTarget)")
        }

        #expect(try MxrDaemonDiscovery.selectionIsCurrent(statePath: stateURL.path, expectedGeneration: 4))
        #expect(try !MxrDaemonDiscovery.selectionIsCurrent(statePath: stateURL.path, expectedGeneration: 3))
    }

    @Test func rejectsUnsupportedDaemonAddrScheme() {
        #expect(throws: MxrError.self) {
            _ = try MxrDaemonDiscovery.resolve(environment: ["MXR_DAEMON_ADDR": "ftp://example.com"])
        }
    }
}
