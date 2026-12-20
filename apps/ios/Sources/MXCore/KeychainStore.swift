import Foundation
import Security

public struct MxrCredentials: Codable, Sendable, Equatable {
    public let serverURL: String
    public let accessToken: String
    public let deviceName: String
    public let clientID: String?
    public let cleanupSecret: String?
    public let workspaceID: String?
    public let recoveryGeneration: String?
    public let capabilities: [String]
    public let isSampleMode: Bool

    public init(
        serverURL: String,
        accessToken: String,
        deviceName: String,
        clientID: String? = nil,
        cleanupSecret: String? = nil,
        workspaceID: String? = nil,
        recoveryGeneration: String? = nil,
        capabilities: [String] = ["mail_read", "mail_send", "mail_triage", "mail_ai"],
        isSampleMode: Bool = false
    ) {
        self.serverURL = serverURL
        self.accessToken = accessToken
        self.deviceName = deviceName
        self.clientID = clientID
        self.cleanupSecret = cleanupSecret
        self.workspaceID = workspaceID
        self.recoveryGeneration = recoveryGeneration
        self.capabilities = capabilities
        self.isSampleMode = isSampleMode
    }

    public var workspaceHeaderJSON: String? {
        guard let workspaceID, let recoveryGeneration else { return nil }
        let payload: [String: String] = [
            "workspace_id": workspaceID,
            "recovery_generation": recoveryGeneration
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys]),
              let text = String(data: data, encoding: .utf8) else {
            return nil
        }
        return text
    }

    public var cacheNamespace: String {
        if isSampleMode {
            return "sample::demo::1"
        }
        let wid = workspaceID ?? "default"
        let gen = recoveryGeneration ?? "0"
        return "\(serverURL)::\(wid)::\(gen)"
    }

    public func hasCapability(_ cap: String) -> Bool {
        if isSampleMode { return true }
        if capabilities.isEmpty { return true }
        return capabilities.contains(cap)
    }

    public func updatingWorkspace(id: String, generation: String, capabilities: [String]? = nil) -> MxrCredentials {
        MxrCredentials(
            serverURL: serverURL,
            accessToken: accessToken,
            deviceName: deviceName,
            clientID: clientID,
            cleanupSecret: cleanupSecret,
            workspaceID: id,
            recoveryGeneration: generation,
            capabilities: capabilities ?? self.capabilities,
            isSampleMode: isSampleMode
        )
    }
}

public enum KeychainError: Error, LocalizedError, Sendable {
    case unexpectedStatus(OSStatus)
    case encodingFailed

    public var errorDescription: String? {
        switch self {
        case .unexpectedStatus(let status):
            return "Keychain error \(status)."
        case .encodingFailed:
            return "Could not encode credentials."
        }
    }
}

public struct KeychainStore: Sendable {
    private let service: String
    private let account: String

    public init(service: String = "xyz.planetaryescape.Mxr", account: String = "primary-server") {
        self.service = service
        self.account = account
    }

    public func save(_ credentials: MxrCredentials) throws {
        guard let data = try? JSONEncoder().encode(credentials) else {
            throw KeychainError.encodingFailed
        }
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account
        ]
        let changes: [String: Any] = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        ]
        var status = SecItemUpdate(query as CFDictionary, changes as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(query.merging(changes) { _, new in new } as CFDictionary, nil)
        }
        guard status == errSecSuccess else {
            throw KeychainError.unexpectedStatus(status)
        }
    }

    public func load() -> MxrCredentials? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        guard status == errSecSuccess, let data = item as? Data else {
            return nil
        }
        return try? JSONDecoder().decode(MxrCredentials.self, from: data)
    }

    public func delete() {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account
        ]
        SecItemDelete(query as CFDictionary)
    }
}
