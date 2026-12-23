import Foundation
import MxrCore

public enum MxrHTTPConnectionKind: String, Sendable, Equatable {
    case local
    case remote
}

public struct MxrHTTPConnection: Sendable {
    public let kind: MxrHTTPConnectionKind
    public let ownHost: Bool
    public let client: MxrHTTPClient
    public let workspace: MxrWorkspaceIdentity
    public let baseURL: String
    public let capabilities: [String]?

    public init(
        kind: MxrHTTPConnectionKind,
        ownHost: Bool,
        client: MxrHTTPClient,
        workspace: MxrWorkspaceIdentity,
        baseURL: String,
        capabilities: [String]? = nil
    ) {
        self.kind = kind
        self.ownHost = ownHost
        self.client = client
        self.workspace = workspace
        self.baseURL = baseURL
        self.capabilities = capabilities
    }
}

public enum MxrBridgeDiscovery {
    public static let defaultPort = 42829
    private static let maxControlFileBytes = 4096
    private static let ownHostProbeTimeout: TimeInterval = 1.0

    public static func connect(
        configDir: String? = nil,
        instance: String? = nil,
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = MxrProfilePaths.defaultHomeDirectory,
        configuration: MxrHTTPConfiguration = MxrHTTPConfiguration(),
        transport: (any MxrHTTPTransport)? = nil
    ) async throws -> MxrHTTPConnection {
        let dir = MxrProfilePaths.configDirectory(
            configDir: configDir,
            instance: instance,
            environment: environment,
            homeDirectory: homeDirectory
        )
        let stateURL = dir.appendingPathComponent("client-connection.json", isDirectory: false)
        let initialState = try MxrProfilePaths.readConnectionState(at: stateURL.path)

        var guardedConfig = configuration
        guardedConfig.selectionStatePath = stateURL.path
        guardedConfig.expectedSelectionState = initialState
        guardedConfig.enforceWorkspace = true

        if let selected = initialState.selected {
            if let expectedWorkspace = selected.workspaceIdentity, !selected.host_id.isEmpty {
                var probeConfig = guardedConfig
                probeConfig.requestTimeout = min(configuration.requestTimeout, ownHostProbeTimeout)
                probeConfig.maxReadRetries = 0
                if let local = try? await openLocal(
                    configDir: dir,
                    ownHost: true,
                    configuration: probeConfig,
                    finalConfiguration: guardedConfig,
                    transport: transport
                ), local.workspace == expectedWorkspace {
                    return local
                }
            }
            return try await openRemote(
                selected: selected,
                configuration: guardedConfig,
                transport: transport
            )
        }

        return try await openLocal(
            configDir: dir,
            ownHost: false,
            configuration: guardedConfig,
            finalConfiguration: guardedConfig,
            transport: transport
        )
    }

    public static func readBridgePort(in configDir: URL) -> Int? {
        let path = configDir.appendingPathComponent("bridge-port", isDirectory: false).path
        guard let raw = readSmallRegularFile(at: path),
              let port = Int(raw),
              port > 0 && port <= 65535 else {
            return nil
        }
        return port
    }

    public static func readBridgeToken(in configDir: URL) -> String? {
        let path = configDir.appendingPathComponent("bridge-token", isDirectory: false).path
        return readSmallRegularFile(at: path)
    }

    private static func openLocal(
        configDir: URL,
        ownHost: Bool,
        configuration probeConfig: MxrHTTPConfiguration,
        finalConfiguration: MxrHTTPConfiguration,
        transport: (any MxrHTTPTransport)?
    ) async throws -> MxrHTTPConnection {
        guard let port = readBridgePort(in: configDir) else {
            throw MxrError.transport(
                message: "No valid bridge port at \(configDir.appendingPathComponent("bridge-port").path)."
            )
        }
        let baseURL = "http://127.0.0.1:\(port)"
        let token = readBridgeToken(in: configDir) ?? ""
        var probeResolved = probeConfig
        probeResolved.enforceWorkspace = false
        probeResolved.autoLocalToken = probeConfig.autoLocalToken || token.isEmpty

        let probeCreds = MxrCredentials(
            serverURL: baseURL,
            accessToken: token,
            deviceName: "MxrSDK"
        )
        let probeClient = MxrHTTPClient(
            credentials: probeCreds,
            configuration: probeResolved,
            transport: transport
        )
        let workspace = try await probeClient.fetchArchiveWorkspace(timeout: probeConfig.requestTimeout)
        let boundCreds = probeCreds.updatingWorkspace(
            id: workspace.workspace_id,
            generation: workspace.recovery_generation
        )
        var boundConfig = finalConfiguration
        boundConfig.autoLocalToken = finalConfiguration.autoLocalToken || token.isEmpty
        let boundClient = MxrHTTPClient(
            credentials: boundCreds,
            configuration: boundConfig,
            workspaceTracker: MxrWorkspaceTracker(initial: workspace),
            transport: transport
        )
        return MxrHTTPConnection(
            kind: .local,
            ownHost: ownHost,
            client: boundClient,
            workspace: workspace,
            baseURL: baseURL,
            capabilities: nil
        )
    }

    private static func openRemote(
        selected: MxrSavedConnectionRegistration,
        configuration: MxrHTTPConfiguration,
        transport: (any MxrHTTPTransport)?
    ) async throws -> MxrHTTPConnection {
        let base = try MxrURLBuilder.normalizeBaseURL(selected.origin)
        let creds = MxrCredentials(
            serverURL: base.absoluteString,
            accessToken: selected.bearerToken,
            deviceName: "MxrSDK",
            clientID: selected.client_id,
            workspaceID: selected.workspace_id,
            recoveryGeneration: selected.recovery_generation,
            capabilities: selected.capabilities
        )
        let client = MxrHTTPClient(
            credentials: creds,
            configuration: configuration,
            workspaceTracker: MxrWorkspaceTracker(initial: selected.workspaceIdentity),
            transport: transport
        )
        let ready = try await client.fetchRemoteReady()
        guard MxrProtocol.isCompatible(
            remoteCurrent: ready.protocol_version,
            remoteMin: ready.min_protocol_version
        ) else {
            throw MxrError.protocolMismatch(
                serverVersion: ready.protocol_version,
                requiredMin: MxrProtocol.minSupportedVersion
            )
        }
        if let expected = selected.workspaceIdentity, expected != ready.workspace {
            throw MxrError.workspaceConflict(
                message: "Remote workspace does not match the saved pairing.",
                expected: expected,
                actual: ready.workspace
            )
        }
        return MxrHTTPConnection(
            kind: .remote,
            ownHost: false,
            client: client,
            workspace: ready.workspace,
            baseURL: base.absoluteString,
            capabilities: ready.capabilities
        )
    }

    private static func readSmallRegularFile(at path: String) -> String? {
        let fileManager = FileManager.default
        guard let attributes = try? fileManager.attributesOfItem(atPath: path),
              let fileType = attributes[.type] as? FileAttributeType,
              fileType == .typeRegular,
              let size = attributes[.size] as? NSNumber,
              size.intValue <= maxControlFileBytes else {
            return nil
        }
        guard let data = try? Data(contentsOf: URL(fileURLWithPath: path)),
              data.count <= maxControlFileBytes,
              let raw = String(data: data, encoding: .utf8) else {
            return nil
        }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }
}
