import Foundation

public enum MxrProtocol {
    public static let currentVersion = 39
    public static let minSupportedVersion = 36
    public static let maxFrameBytes = 16 * 1024 * 1024
    public static let protocolHeader = "x-mxr-protocol"
    public static let workspaceHeader = "x-mxr-workspace"
    public static let offlineHeader = "x-mxr-offline"
    public static let requestIDHeader = "x-mxr-request-id"
    public static let declarationPipeliningHeader = "x-mxr-declaration-pipelining"
    public static let maxAttachmentBytes = 25 * 1024 * 1024
    public static let defaultAttachmentChunkBytes = 256 * 1024

    public static func isCompatible(
        localCurrent: Int = currentVersion,
        localMin: Int = minSupportedVersion,
        remoteCurrent: Int,
        remoteMin: Int
    ) -> Bool {
        localMin <= localCurrent
            && remoteMin <= remoteCurrent
            && remoteMin <= localCurrent
            && localMin <= remoteCurrent
    }

    public static func isServerVersionSupported(_ serverVersion: Int) -> Bool {
        serverVersion >= minSupportedVersion
    }
}

public enum MxrClientKind: String, Codable, Sendable, Equatable, Hashable, CaseIterable {
    case human
    case tui
    case cli
    case script
    case web
    case daemon
    case agent
    case mcp
    case assistant
}

public enum MxrIPCErrorKind: String, Codable, Sendable, Equatable, Hashable {
    case invalidRequest = "invalid_request"
    case notFound = "not_found"
    case auth
    case policy
    case provider
    case rateLimited = "rate_limited"
    case store
    case unsupported
    case `internal`

    public var isRetryable: Bool {
        self == .provider || self == .rateLimited
    }
}
