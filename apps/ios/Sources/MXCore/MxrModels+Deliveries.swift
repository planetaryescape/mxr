import Foundation

public struct MxrDeliveryItem: Codable, Sendable, Hashable {
    public let name: String
    public let quantity: Int64?

    public init(name: String, quantity: Int64? = nil) {
        self.name = name
        self.quantity = quantity
    }
}

public struct MxrDelivery: Codable, Sendable, Identifiable, Hashable {
    public let id: String
    public let account_id: String
    public let merchant: String?
    public let carrier: String?
    public let tracking_number: String?
    public let tracking_url: String?
    public let order_number: String?
    public let status: String
    public let eta_from: Date?
    public let eta_until: Date?
    public let delivered_at: Date?
    public let items: [MxrDeliveryItem]
    public let thread_id: String?
    public let last_event_at: Date?

    public init(
        id: String,
        account_id: String,
        merchant: String? = nil,
        carrier: String? = nil,
        tracking_number: String? = nil,
        tracking_url: String? = nil,
        order_number: String? = nil,
        status: String,
        eta_from: Date? = nil,
        eta_until: Date? = nil,
        delivered_at: Date? = nil,
        items: [MxrDeliveryItem] = [],
        thread_id: String? = nil,
        last_event_at: Date? = nil
    ) {
        self.id = id
        self.account_id = account_id
        self.merchant = merchant
        self.carrier = carrier
        self.tracking_number = tracking_number
        self.tracking_url = tracking_url
        self.order_number = order_number
        self.status = status
        self.eta_from = eta_from
        self.eta_until = eta_until
        self.delivered_at = delivered_at
        self.items = items
        self.thread_id = thread_id
        self.last_event_at = last_event_at
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        account_id = try c.decode(String.self, forKey: .account_id)
        merchant = try c.decodeIfPresent(String.self, forKey: .merchant)
        carrier = try c.decodeIfPresent(String.self, forKey: .carrier)
        tracking_number = try c.decodeIfPresent(String.self, forKey: .tracking_number)
        tracking_url = try c.decodeIfPresent(String.self, forKey: .tracking_url)
        order_number = try c.decodeIfPresent(String.self, forKey: .order_number)
        status = try c.decode(String.self, forKey: .status)
        eta_from = try c.decodeIfPresent(Date.self, forKey: .eta_from)
        eta_until = try c.decodeIfPresent(Date.self, forKey: .eta_until)
        delivered_at = try c.decodeIfPresent(Date.self, forKey: .delivered_at)
        items = try c.decodeIfPresent([MxrDeliveryItem].self, forKey: .items) ?? []
        thread_id = try c.decodeIfPresent(String.self, forKey: .thread_id)
        last_event_at = try c.decodeIfPresent(Date.self, forKey: .last_event_at)
    }

    public var trackingLink: URL? {
        guard let raw = tracking_url?.trimmingCharacters(in: .whitespacesAndNewlines),
              let url = URL(string: raw),
              let scheme = url.scheme?.lowercased(),
              scheme == "https" || scheme == "http",
              url.host?.isEmpty == false else {
            return nil
        }
        return url
    }
}

public struct MxrDeliveriesEnvelope: Codable, Sendable {
    public let deliveries: [MxrDelivery]
}

public struct MxrDeliveryEnvelope: Codable, Sendable {
    public let delivery: MxrDelivery?
}
