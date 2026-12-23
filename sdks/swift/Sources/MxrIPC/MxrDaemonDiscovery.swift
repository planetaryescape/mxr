import Foundation
import MxrCore

public enum MxrDaemonTarget: Sendable, Equatable {
    case unixSocket(
        path: String,
        selectionStatePath: String? = nil,
        selectionGeneration: UInt64? = nil,
        selectionState: MxrSavedConnectionState? = nil
    )
    case pairedRemote(
        origin: String,
        clientID: String,
        secret: String,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        allowInsecureLoopback: Bool = false,
        selectionStatePath: String? = nil,
        selectionGeneration: UInt64? = nil,
        selectionState: MxrSavedConnectionState? = nil
    )

    public var selectionStatePath: String? {
        switch self {
        case .unixSocket(_, let path, _, _):
            return path
        case .pairedRemote(_, _, _, _, _, let path, _, _):
            return path
        }
    }

    public var selectionGeneration: UInt64? {
        switch self {
        case .unixSocket(_, _, let generation, _):
            return generation
        case .pairedRemote(_, _, _, _, _, _, let generation, _):
            return generation
        }
    }

    public var selectionState: MxrSavedConnectionState? {
        switch self {
        case .unixSocket(_, _, _, let state):
            return state
        case .pairedRemote(_, _, _, _, _, _, _, let state):
            return state
        }
    }

    public var isRemote: Bool {
        if case .pairedRemote = self { return true }
        return false
    }
}

public enum MxrDaemonDiscovery {
    public static let defaultInstanceName = MxrProfilePaths.defaultInstanceName

    public static func instanceName(
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) -> String {
        MxrProfilePaths.instanceName(environment: environment)
    }

    public static func configDirectory(
        configDir: String? = nil,
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) -> URL {
        MxrProfilePaths.configDirectory(
            configDir: configDir,
            environment: environment,
            homeDirectory: homeDirectory
        )
    }

    public static func connectionStatePath(
        configDir: String? = nil,
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) -> URL {
        MxrProfilePaths.connectionStatePath(
            configDir: configDir,
            environment: environment,
            homeDirectory: homeDirectory
        )
    }

    public static func defaultSocketPath(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) -> String {
        if let explicitPath = MxrProfilePaths.nonEmptyPreservingWhitespace(environment["MXR_SOCKET_PATH"]) {
            return explicitPath
        }
        if let explicitSocket = MxrProfilePaths.nonEmptyPreservingWhitespace(environment["MXR_SOCKET"]) {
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
        if let runtime = MxrProfilePaths.nonEmptyPreservingWhitespace(environment["XDG_RUNTIME_DIR"]) {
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
        try MxrProfilePaths.readConnectionState(at: path)
    }

    public static func selectionIsCurrent(
        statePath: String?,
        expectedGeneration: UInt64?,
        expectedState: MxrSavedConnectionState? = nil
    ) throws -> Bool {
        try MxrProfilePaths.selectionIsCurrent(
            statePath: statePath,
            expectedGeneration: expectedGeneration,
            expectedState: expectedState
        )
    }

    public static func resolve(
        configDir: String? = nil,
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) throws -> MxrDaemonTarget {
        if configDir == nil,
           let addr = MxrProfilePaths.nonEmptyPreservingWhitespace(environment["MXR_DAEMON_ADDR"]) {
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

        let stateURL = connectionStatePath(
            configDir: configDir,
            environment: environment,
            homeDirectory: homeDirectory
        )
        let state = try readConnectionState(at: stateURL.path)
        if let selected = state.selected {
            return .pairedRemote(
                origin: selected.origin,
                clientID: selected.client_id,
                secret: selected.mail_secret,
                expectedWorkspace: selected.workspaceIdentity,
                allowInsecureLoopback: false,
                selectionStatePath: stateURL.path,
                selectionGeneration: state.generation,
                selectionState: state
            )
        }

        let socketPath = defaultSocketPath(environment: environment, homeDirectory: homeDirectory)
        return .unixSocket(
            path: socketPath,
            selectionStatePath: stateURL.path,
            selectionGeneration: state.generation,
            selectionState: state
        )
    }
}
