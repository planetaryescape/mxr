import CryptoKit
import Foundation
import Security

public struct PairingDraftSecrets: Sendable, Equatable {
    public let mailSecret: String
    public let cleanupSecret: String
    public let mailVerifier: String
    public let cleanupVerifier: String

    public init(
        mailSecret: String,
        cleanupSecret: String,
        mailVerifier: String,
        cleanupVerifier: String
    ) {
        self.mailSecret = mailSecret
        self.cleanupSecret = cleanupSecret
        self.mailVerifier = mailVerifier
        self.cleanupVerifier = cleanupVerifier
    }

    public static func generate() -> PairingDraftSecrets {
        let mail = randomHex64()
        let cleanup = randomHex64()
        return PairingDraftSecrets(
            mailSecret: mail,
            cleanupSecret: cleanup,
            mailVerifier: sha256Hex(mail),
            cleanupVerifier: sha256Hex(cleanup)
        )
    }

    private static func randomHex64() -> String {
        var bytes = [UInt8](repeating: 0, count: 32)
        _ = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        return bytes.map { String(format: "%02x", $0) }.joined()
    }

    private static func sha256Hex(_ input: String) -> String {
        let digest = SHA256.hash(data: Data(input.utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }
}

public struct MxrPendingPairing: Codable, Sendable, Equatable {
    public let request_id: String
    public let challenge: String
    public let expires_at: Date?
    public let name: String?
    public let capabilities: [String]

    enum CodingKeys: String, CodingKey {
        case request_id, challenge, expires_at, name, capabilities
    }

    public init(
        request_id: String,
        challenge: String,
        expires_at: Date? = nil,
        name: String? = nil,
        capabilities: [String] = []
    ) {
        self.request_id = request_id
        self.challenge = challenge
        self.expires_at = expires_at
        self.name = name
        self.capabilities = capabilities
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        request_id = try container.decode(String.self, forKey: .request_id)
        challenge = try container.decode(String.self, forKey: .challenge)
        expires_at = try container.decodeIfPresent(Date.self, forKey: .expires_at)
        name = try container.decodeIfPresent(String.self, forKey: .name)
        capabilities = try container.decodeIfPresent([String].self, forKey: .capabilities) ?? []
    }
}

public struct MxrRegisteredClient: Codable, Sendable, Equatable {
    public let client_id: String
    public let name: String
    public let capabilities: [String]
    public let created_at: Date?
    public let expires_at: Date?
    public let revoked_at: Date?

    enum CodingKeys: String, CodingKey {
        case client_id, name, capabilities, created_at, expires_at, revoked_at
    }

    public init(
        client_id: String,
        name: String,
        capabilities: [String],
        created_at: Date? = nil,
        expires_at: Date? = nil,
        revoked_at: Date? = nil
    ) {
        self.client_id = client_id
        self.name = name
        self.capabilities = capabilities
        self.created_at = created_at
        self.expires_at = expires_at
        self.revoked_at = revoked_at
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        client_id = try container.decode(String.self, forKey: .client_id)
        name = try container.decodeIfPresent(String.self, forKey: .name) ?? "iPhone"
        capabilities = try container.decodeIfPresent([String].self, forKey: .capabilities) ?? []
        created_at = try container.decodeIfPresent(Date.self, forKey: .created_at)
        expires_at = try container.decodeIfPresent(Date.self, forKey: .expires_at)
        revoked_at = try container.decodeIfPresent(Date.self, forKey: .revoked_at)
    }
}

public struct MxrPairingOuterEnvelope: Codable, Sendable, Equatable {
    public let kind: String?
    public let response: MxrPairingInnerResponse?

    public init(kind: String? = nil, response: MxrPairingInnerResponse? = nil) {
        self.kind = kind
        self.response = response
    }
}

public struct MxrPairingInnerResponse: Codable, Sendable, Equatable {
    public let result: String?
    public let pairing: MxrPendingPairing?
    public let client: MxrRegisteredClient?
    public let status: String?

    public init(
        result: String? = nil,
        pairing: MxrPendingPairing? = nil,
        client: MxrRegisteredClient? = nil,
        status: String? = nil
    ) {
        self.result = result
        self.pairing = pairing
        self.client = client
        self.status = status
    }
}
