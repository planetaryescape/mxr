import Foundation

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

    public var bearerToken: String {
        "\(client_id):\(mail_secret)"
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

public enum MxrProfilePaths {
    public static let defaultInstanceName = "mxr"

    public static var defaultHomeDirectory: URL {
        #if os(macOS)
        return FileManager.default.homeDirectoryForCurrentUser
        #else
        return URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true)
        #endif
    }

    public static func instanceName(
        instance: String? = nil,
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) -> String {
        if let explicit = trimmedNonEmpty(instance) {
            return explicit
        }
        if let fromEnv = trimmedNonEmpty(environment["MXR_INSTANCE"]) {
            return fromEnv
        }
        return defaultInstanceName
    }

    public static func configDirectory(
        configDir: String? = nil,
        instance: String? = nil,
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = MxrProfilePaths.defaultHomeDirectory
    ) -> URL {
        if let explicit = nonEmptyPreservingWhitespace(configDir) {
            return URL(fileURLWithPath: explicit, isDirectory: true)
        }
        if let override = nonEmptyPreservingWhitespace(environment["MXR_CONFIG_DIR"]) {
            return URL(fileURLWithPath: override, isDirectory: true)
        }
        let resolvedInstance = instanceName(instance: instance, environment: environment)
        #if os(macOS)
        return homeDirectory
            .appendingPathComponent("Library", isDirectory: true)
            .appendingPathComponent("Application Support", isDirectory: true)
            .appendingPathComponent(resolvedInstance, isDirectory: true)
        #else
        if let xdg = nonEmptyPreservingWhitespace(environment["XDG_CONFIG_HOME"]) {
            return URL(fileURLWithPath: xdg, isDirectory: true)
                .appendingPathComponent(resolvedInstance, isDirectory: true)
        }
        return homeDirectory
            .appendingPathComponent(".config", isDirectory: true)
            .appendingPathComponent(resolvedInstance, isDirectory: true)
        #endif
    }

    public static func connectionStatePath(
        configDir: String? = nil,
        instance: String? = nil,
        environment: [String: String] = ProcessInfo.processInfo.environment,
        homeDirectory: URL = MxrProfilePaths.defaultHomeDirectory
    ) -> URL {
        configDirectory(
            configDir: configDir,
            instance: instance,
            environment: environment,
            homeDirectory: homeDirectory
        )
        .appendingPathComponent("client-connection.json", isDirectory: false)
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
        expectedGeneration: UInt64?,
        expectedState: MxrSavedConnectionState? = nil
    ) throws -> Bool {
        guard let statePath else {
            return true
        }
        if let expectedState {
            let current = try readConnectionState(at: statePath)
            return current == expectedState
        }
        guard let expectedGeneration else {
            return true
        }
        let current = try readConnectionState(at: statePath)
        return current.generation == expectedGeneration
    }

    public static func nonEmptyPreservingWhitespace(_ value: String?) -> String? {
        guard let value, !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            return nil
        }
        return value
    }

    public static func trimmedNonEmpty(_ value: String?) -> String? {
        guard let value else { return nil }
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }
}
