import Foundation

public struct MxrCredentials: Codable, Sendable, Equatable, Hashable {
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
        capabilities: [String] = MxrRemoteCapability.mailOrder,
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

    public var workspaceIdentity: MxrWorkspaceIdentity? {
        guard let workspaceID, let recoveryGeneration, !workspaceID.isEmpty, !recoveryGeneration.isEmpty else {
            return nil
        }
        return MxrWorkspaceIdentity(workspace_id: workspaceID, recovery_generation: recoveryGeneration)
    }

    public var workspaceHeaderJSON: String? {
        workspaceIdentity?.headerJSON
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

    public func updatingWorkspace(
        id: String,
        generation: String,
        capabilities: [String]? = nil
    ) -> MxrCredentials {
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

public enum MxrURLBuilder {
    public static func normalizeBaseURL(_ raw: String) throws -> URL {
        var trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        while trimmed.hasSuffix("/") {
            trimmed.removeLast()
        }
        guard !trimmed.isEmpty else {
            throw MxrError.invalidURL
        }
        if !trimmed.contains("://") {
            let host = URLComponents(string: "http://" + trimmed)?.host?.lowercased()
            let isLocal = host == "127.0.0.1" || host == "localhost" || host == "::1" || host == "[::1]"
            trimmed = (isLocal ? "http://" : "https://") + trimmed
        }
        guard let url = URL(string: trimmed),
              let scheme = url.scheme?.lowercased(),
              (scheme == "http" || scheme == "https"),
              let host = url.host,
              !host.isEmpty else {
            throw MxrError.invalidURL
        }
        return url
    }

    public static func buildURL(
        base: URL,
        pathSegments: [String],
        query: [URLQueryItem] = []
    ) throws -> URL {
        guard var components = URLComponents(url: base, resolvingAgainstBaseURL: false) else {
            throw MxrError.invalidURL
        }
        var allowed = CharacterSet.urlPathAllowed
        allowed.remove(charactersIn: "/:")
        let encodedSegments = pathSegments.map { segment in
            segment.addingPercentEncoding(withAllowedCharacters: allowed) ?? segment
        }
        var prefix = components.percentEncodedPath
        while prefix.hasSuffix("/") {
            prefix.removeLast()
        }
        components.percentEncodedPath = prefix + "/" + encodedSegments.joined(separator: "/")
        if !query.isEmpty {
            components.queryItems = query
        }
        guard let url = components.url else {
            throw MxrError.invalidURL
        }
        return url
    }

    public static func buildURL(
        base: URL,
        path: String,
        query: [URLQueryItem] = []
    ) throws -> URL {
        let cleanPath = path.hasPrefix("/") ? String(path.dropFirst()) : path
        var components = URLComponents(
            url: base.appendingPathComponent(cleanPath),
            resolvingAgainstBaseURL: false
        )
        if !query.isEmpty {
            components?.queryItems = query
        }
        guard let url = components?.url else {
            throw MxrError.invalidURL
        }
        return url
    }

    public static func validateAccessKeyShape(_ raw: String) -> String? {
        let key = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if key.isEmpty { return "Paste an access key from your server." }
        if key.contains(":") {
            let parts = key.split(separator: ":", maxSplits: 1).map(String.init)
            guard parts.count == 2 else { return "Key must look like client-id:64-hex-secret." }
            let id = parts[0]
            let secret = parts[1]
            if id.isEmpty || id.hasPrefix("browser:") {
                return "The client ID before the colon is not valid."
            }
            let hexSet = CharacterSet(charactersIn: "0123456789abcdef")
            if secret.count != 64 || secret.unicodeScalars.contains(where: { !hexSet.contains($0) }) {
                return "The secret after the colon must be 64 lowercase hex characters."
            }
            return nil
        }
        return nil
    }
}
