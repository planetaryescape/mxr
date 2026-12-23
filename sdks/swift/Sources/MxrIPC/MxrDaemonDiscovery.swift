import Foundation
import MxrCore

public struct MxrSavedConnectionRegistration: Codable, Sendable, Equatable {
    public let capabilities: [String]
    public let origin: String
    public let client_id: String
    public let host_id: String
    public let workspace_id: String
    public let recovery_generation: String
    public let mail_secret: String
    public let cleanup_secret: String

    enum CodingKeys: String, CodingKey {
        case capabilities, origin, client_id, host_id, workspace_id, recovery_generation, mail_secret, cleanup_secret
    }

    public init(
        capabilities: [String] = [MxrRemoteCapability.read],
        origin: String,
        client_id: String,
        host_id: String,
        workspace_id: String,
        recovery_generation: String,
        mail_secret: String,
        cleanup_secret: String
    ) {
        self.capabilities = capabilities
        self.origin = origin
        self.client_id = client_id
        self.host_id = host_id
        self.workspace_id = workspace_id
        self.recovery_generation = recovery_generation
        self.mail_secret = mail_secret
        self.cleanup_secret = cleanup_secret
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        capabilities = try container.decodeIfPresent([String].self, forKey: .capabilities) ?? [MxrRemoteCapability.read]
        origin = try container.decode(String.self, forKey: .origin)
        client_id = try container.decode(String.self, forKey: .client_id)
        host_id = try container.decode(String.self, forKey: .host_id)
        workspace_id = try container.decode(String.self, forKey: .workspace_id)
        recovery_generation = try container.decode(String.self, forKey: .recovery_generation)
        mail_secret = try container.decode(String.self, forKey: .mail_secret)
        cleanup_secret = try container.decode(String.self, forKey: .cleanup_secret)
    }

    public var workspaceIdentity: MxrWorkspaceIdentity? {
        guard !workspace_id.isEmpty, !recovery_generation.isEmpty else { return nil }
        return MxrWorkspaceIdentity(workspace_id: workspace_id, recovery_generation: recovery_generation)
    }
}

public struct MxrSavedConnectionState: Codable, Sendable, Equatable {
    public let generation: UInt64
    public let selected: MxrSavedConnectionRegistration?

    enum CodingKeys: String, CodingKey {
        case generation, selected
    }

    public init(generation: UInt64 = 0, selected: MxrSavedConnectionRegistration? = nil) {
        self.generation = generation
        self.selected = selected
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        generation = try container.decodeIfPresent(UInt64.self, forKey: .generation) ?? 0
        selected = try container.decodeIfPresent(MxrSavedConnectionRegistration.self, forKey: .selected)
    }
}

public enum MxrDaemonTarget: Sendable, Equatable {
    case unixSocket(
        path: String,
        selectionStatePath: String? = nil,
        selectionGeneration: UInt64? = nil
    )
    case pairedRemote(
        origin: String,
        clientID: String,
        secret: String,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        allowInsecureLoopback: Bool = false,
        selectionStatePath: String? = nil,
        selectionGeneration: UInt64? = nil
    )

    public var selectionStatePath: String? {
        switch self {
        case .unixSocket(_, let path, _):
            return path
        case .pairedRemote(_, _, _, _, _, let path, _):
            return path
        }
    }

    public var selectionGeneration: UInt64? {
        switch self {
        case .unixSocket(_, _, let generation):
            return generation
        case .pairedRemote(_, _, _, _, _, _, let generation):
            return generation
        }
    }

    public var isRemote: Bool {
        if case .pairedRemote = self { return true }
        return false
    }
}

public enum MxrDaemonDiscovery {
    public static let defaultInstanceName = "mxr"

    public static func instanceName(
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) -> String {
        if let raw = environment["MXR_INSTANCE"]?.trimmingCharacters(in: .whitespacesAndNewlines),
           !raw.isEmpty {
            return raw
        }
        return defaultInstanceName
    }

    public static func configDirectory(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) -> URL {
        if let override = nonEmpty(environment["MXR_CONFIG_DIR"]) {
            return URL(fileURLWithPath: override, isDirectory: true)
        }
        #if os(macOS)
        return homeDirectory
            .appendingPathComponent("Library", isDirectory: true)
            .appendingPathComponent("Application Support", isDirectory: true)
            .appendingPathComponent(instanceName(environment: environment), isDirectory: true)
        #else
        if let xdg = nonEmpty(environment["XDG_CONFIG_HOME"]) {
            return URL(fileURLWithPath: xdg, isDirectory: true)
                .appendingPathComponent(instanceName(environment: environment), isDirectory: true)
        }
        return homeDirectory
            .appendingPathComponent(".config", isDirectory: true)
            .appendingPathComponent(instanceName(environment: environment), isDirectory: true)
        #endif
    }

    public static func connectionStatePath(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) -> URL {
        configDirectory(environment: environment, homeDirectory: homeDirectory)
            .appendingPathComponent("client-connection.json", isDirectory: false)
    }

    public static func defaultSocketPath(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) -> String {
        if let explicitPath = nonEmpty(environment["MXR_SOCKET_PATH"]) {
            return explicitPath
        }
        if let explicitSocket = nonEmpty(environment["MXR_SOCKET"]) {
            return explicitSocket
        }
        #if os(macOS)
        return homeDirectory
            .appendingPathComponent("Library", isDirectory: true)
            .appendingPathComponent("Application Support", isDirectory: true)
            .appendingPathComponent(instanceName(environment: environment), isDirectory: true)
            .appendingPathComponent("mxr.sock", isDirectory: false)
            .path
        #else
        let baseDir: URL
        if let runtime = nonEmpty(environment["XDG_RUNTIME_DIR"]) {
            baseDir = URL(fileURLWithPath: runtime, isDirectory: true)
        } else {
            baseDir = URL(fileURLWithPath: "/tmp", isDirectory: true)
        }
        return baseDir
            .appendingPathComponent(instanceName(environment: environment), isDirectory: true)
            .appendingPathComponent("mxr.sock", isDirectory: false)
            .path
        #endif
    }

    public static func readConnectionState(at path: String) throws -> MxrSavedConnectionState {
        let fileManager = FileManager.default
        guard fileManager.fileExists(atPath: path) else {
            return MxrSavedConnectionState()
        }
        let data: Data
        do {
            data = try Data(contentsOf: URL(fileURLWithPath: path))
        } catch {
            throw MxrError.transport(message: "Could not read client connection state at \(path): \(error.localizedDescription)")
        }
        do {
            return try MxrJSON.makeDecoder().decode(MxrSavedConnectionState.self, from: data)
        } catch {
            throw MxrError.decoding(message: "Invalid saved client connection state at \(path); preserve it for recovery.")
        }
    }

    public static func selectionIsCurrent(
        statePath: String?,
        expectedGeneration: UInt64?
    ) throws -> Bool {
        guard let statePath, let expectedGeneration else {
            return true
        }
        let current = try readConnectionState(at: statePath)
        return current.generation == expectedGeneration
    }

    public static func resolve(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) throws -> MxrDaemonTarget {
        if let addr = nonEmpty(environment["MXR_DAEMON_ADDR"]) {
            if addr.hasPrefix("unix://") {
                let socketPath = String(addr.dropFirst("unix://".count))
                guard !socketPath.isEmpty else {
                    throw MxrError.transport(message: "MXR_DAEMON_ADDR unix:// path is empty.")
                }
                return .unixSocket(path: socketPath)
            }
            throw MxrError.transport(
                message: "Unsupported MXR_DAEMON_ADDR scheme. Use unix://<path> or configure a paired remote host."
            )
        }

        if let explicitSocket = nonEmpty(environment["MXR_SOCKET_PATH"]) ?? nonEmpty(environment["MXR_SOCKET"]) {
            return .unixSocket(path: explicitSocket)
        }

        let stateURL = connectionStatePath(environment: environment, homeDirectory: homeDirectory)
        let state = try readConnectionState(at: stateURL.path)
        if let selected = state.selected {
            return .pairedRemote(
                origin: selected.origin,
                clientID: selected.client_id,
                secret: selected.mail_secret,
                expectedWorkspace: selected.workspaceIdentity,
                allowInsecureLoopback: false,
                selectionStatePath: stateURL.path,
                selectionGeneration: state.generation
            )
        }

        let socketPath = defaultSocketPath(environment: environment, homeDirectory: homeDirectory)
        return .unixSocket(
            path: socketPath,
            selectionStatePath: stateURL.path,
            selectionGeneration: state.generation
        )
    }

    private static func nonEmpty(_ value: String?) -> String? {
        guard let trimmed = value?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        return trimmed
    }
}
