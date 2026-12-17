import Foundation

extension MxrAPIClient {
    public func fetchDeliveries(filter: String, accountID: String? = nil) async throws -> [MxrDelivery] {
        var query = [URLQueryItem(name: "filter", value: filter)]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrDeliveriesEnvelope = try await get("/api/v1/mail/deliveries", query: query)
        return env.deliveries
    }

    public func resolveDelivery(id: String) async throws {
        let _: MxrDeliveryEnvelope = try await post("/api/v1/mail/deliveries/\(Self.pathSegment(id))/resolve", body: MxrEmptyBody())
    }

    public func dismissDelivery(id: String) async throws {
        struct Resp: Decodable { let ok: Bool? }
        let _: Resp = try await post("/api/v1/mail/deliveries/\(Self.pathSegment(id))/dismiss", body: MxrEmptyBody())
    }

    public func reopenDelivery(id: String) async throws {
        let _: MxrDeliveryEnvelope = try await post("/api/v1/mail/deliveries/\(Self.pathSegment(id))/reopen", body: MxrEmptyBody())
    }

    static func pathSegment(_ raw: String) -> String {
        var allowed = CharacterSet.urlPathAllowed
        allowed.remove(charactersIn: "/?#")
        return raw.addingPercentEncoding(withAllowedCharacters: allowed) ?? raw
    }
}

public struct MxrEmptyBody: Encodable, Sendable {
    public init() {}
}
