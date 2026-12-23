import Foundation
import MxrCore

extension MxrHTTPClient {
    public func startPairing(
        serverURL: String,
        deviceName: String,
        capabilities: [String],
        secrets: PairingDraftSecrets
    ) async throws -> MxrPendingPairing {
        let base = try MxrURLBuilder.normalizeBaseURL(serverURL)
        struct Body: Encodable {
            let action = "StartPairing"
            let name: String
            let capabilities: [String]
            let mail_verifier: String
            let cleanup_verifier: String
        }
        let url = try MxrURLBuilder.buildURL(base: base, path: "/api/v1/remote/pairings")
        let payload = try encoder.encode(
            Body(
                name: deviceName,
                capabilities: capabilities,
                mail_verifier: secrets.mailVerifier,
                cleanup_verifier: secrets.cleanupVerifier
            )
        )
        let request = MxrHTTPRequest(
            method: .post,
            url: url,
            headers: [
                "Content-Type": "application/json",
                "Accept": "application/json"
            ],
            body: payload
        )
        let response = try await sendRaw(request, captureWorkspace: false, allowRetry: false)
        let env = try decode(MxrPairingOuterEnvelope.self, from: response.data)
        if let pairing = env.response?.pairing {
            return pairing
        }
        throw MxrError.decoding(message: "Missing pairing payload.")
    }

    public func claimPairing(
        serverURL: String,
        requestID: String,
        secrets: PairingDraftSecrets
    ) async throws -> MxrRegisteredClient {
        let base = try MxrURLBuilder.normalizeBaseURL(serverURL)
        struct Body: Encodable {
            let action = "ClaimPairing"
            let request_id: String
            let mail_secret: String
            let cleanup_secret: String
        }
        let url = try MxrURLBuilder.buildURL(base: base, path: "/api/v1/remote/pairings")
        let payload = try encoder.encode(
            Body(
                request_id: requestID,
                mail_secret: secrets.mailSecret,
                cleanup_secret: secrets.cleanupSecret
            )
        )
        let request = MxrHTTPRequest(
            method: .post,
            url: url,
            headers: [
                "Content-Type": "application/json",
                "Accept": "application/json"
            ],
            body: payload
        )
        do {
            let response = try await sendRaw(request, captureWorkspace: false, allowRetry: false)
            let env = try decode(MxrPairingOuterEnvelope.self, from: response.data)
            if let client = env.response?.client {
                return client
            }
            if let status = env.response?.status?.lowercased() {
                if status.contains("reject") || status.contains("denied") {
                    throw MxrError.pairingRejected
                }
                if status.contains("expir") {
                    throw MxrError.pairingExpired
                }
            }
            throw MxrError.pairingPending
        } catch let error as MxrError {
            if case .server(_, let code, let message, _) = error {
                let lower = ((code ?? "") + " " + message).lowercased()
                if lower.contains("pending") || lower.contains("not approved") || lower.contains("awaiting") {
                    throw MxrError.pairingPending
                }
                if lower.contains("reject") || lower.contains("denied") {
                    throw MxrError.pairingRejected
                }
                if lower.contains("expir") {
                    throw MxrError.pairingExpired
                }
            }
            throw error
        }
    }

    public func abandonPairing(
        serverURL: String,
        requestID: String,
        cleanupSecret: String
    ) async {
        guard let base = try? MxrURLBuilder.normalizeBaseURL(serverURL),
              let url = try? MxrURLBuilder.buildURL(base: base, path: "/api/v1/remote/self/deregister") else {
            return
        }
        struct Body: Encodable {
            let action = "AbandonPairing"
            let request_id: String
            let cleanup_secret: String
        }
        guard let body = try? encoder.encode(Body(request_id: requestID, cleanup_secret: cleanupSecret)) else {
            return
        }
        let request = MxrHTTPRequest(
            method: .post,
            url: url,
            headers: ["Content-Type": "application/json"],
            body: body
        )
        await sendUnauthenticatedBestEffort(request)
    }

    public func deregisterSelf() async {
        guard let creds = currentCredentials(),
              let clientID = creds.clientID,
              let cleanupSecret = creds.cleanupSecret,
              let base = try? MxrURLBuilder.normalizeBaseURL(creds.serverURL),
              let url = try? MxrURLBuilder.buildURL(base: base, path: "/api/v1/remote/self/deregister") else {
            return
        }
        struct Body: Encodable {
            let action = "Cleanup"
            let client_id: String
            let cleanup_secret: String
        }
        guard let body = try? encoder.encode(Body(client_id: clientID, cleanup_secret: cleanupSecret)) else {
            return
        }
        let request = MxrHTTPRequest(
            method: .post,
            url: url,
            headers: ["Content-Type": "application/json"],
            body: body
        )
        await sendUnauthenticatedBestEffort(request)
    }
}
