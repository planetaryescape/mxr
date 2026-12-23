import Foundation

public enum MxrError: Error, LocalizedError, Sendable, Equatable {
    case invalidURL
    case unreachable(host: String, detail: String? = nil)
    case transport(message: String)
    case timeout(seconds: Double)
    case cancelled
    case unauthorized(message: String)
    case workspaceConflict(
        message: String,
        expected: MxrWorkspaceIdentity? = nil,
        actual: MxrWorkspaceIdentity? = nil
    )
    case protocolMismatch(serverVersion: Int, requiredMin: Int, message: String? = nil)
    case selectionChanged(message: String)
    case permissionRequired(MxrPermissionRequired)
    case server(status: Int, code: String?, message: String, retryAfterSeconds: Double? = nil)
    case daemon(kind: MxrIPCErrorKind, code: String?, message: String, retryable: Bool)
    case framing(message: String)
    case decoding(message: String)
    case pairingPending
    case pairingRejected
    case pairingExpired

    public var errorDescription: String? {
        switch self {
        case .invalidURL:
            return "Enter a valid server address, such as https://mxr.example.com."
        case .unreachable(let host, let detail):
            if let detail, !detail.isEmpty {
                return "No mxr server answered at \(host): \(detail)"
            }
            return "No mxr server answered at \(host)."
        case .transport(let message):
            return message.isEmpty ? "The mxr transport failed." : message
        case .timeout(let seconds):
            return "The mxr request timed out after \(Int(seconds.rounded())) seconds."
        case .cancelled:
            return "The mxr request was cancelled."
        case .unauthorized(let message):
            return message.isEmpty ? "The server did not accept this access key." : message
        case .workspaceConflict(let message, _, _):
            return message.isEmpty ? "The server workspace changed. Refresh to continue." : message
        case .protocolMismatch(let serverVersion, let requiredMin, let message):
            if let message, !message.isEmpty {
                return message
            }
            return "This server uses protocol \(serverVersion). The client needs protocol \(requiredMin) or later."
        case .selectionChanged(let message):
            return message.isEmpty
                ? "Saved connection changed. Close and reopen this client."
                : message
        case .permissionRequired(let permission):
            return permission.message
        case .server(_, _, let message, _):
            return message
        case .daemon(_, _, let message, _):
            return message
        case .framing(let message):
            return message
        case .decoding(let detail):
            return "Could not read the server response: \(detail)"
        case .pairingPending:
            return "Waiting for approval on your computer."
        case .pairingRejected:
            return "The computer turned this request down."
        case .pairingExpired:
            return "This request expired after 10 minutes."
        }
    }

    public var isWorkspaceConflict: Bool {
        switch self {
        case .workspaceConflict:
            return true
        case .server(_, let code, _, _):
            return code == "workspace_conflict" || code == "workspace_owner_required"
        case .daemon(_, let code, _, _):
            return code == "workspace_conflict" || code == "workspace_owner_required"
        default:
            return false
        }
    }

    public var isRetryableRead: Bool {
        switch self {
        case .unreachable, .transport, .timeout:
            return true
        case .server(let status, let code, _, _):
            if status == 429 || status == 502 || status == 503 || status == 504 {
                return true
            }
            return status >= 500 && code == "connect"
        case .daemon(let kind, _, _, let retryable):
            return retryable || kind.isRetryable
        default:
            return false
        }
    }

    public var isTerminalAuthOrProtocol: Bool {
        switch self {
        case .unauthorized, .protocolMismatch, .permissionRequired, .selectionChanged:
            return true
        default:
            return false
        }
    }
}

public struct MxrAPIErrorPayload: Codable, Sendable, Equatable {
    public let error: String?
    public let message: String?
    public let code: String?

    public init(error: String? = nil, message: String? = nil, code: String? = nil) {
        self.error = error
        self.message = message
        self.code = code
    }

    public var resolvedMessage: String? {
        if let error, !error.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return error
        }
        if let message, !message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return message
        }
        return nil
    }
}
