import Foundation

enum DeliveryText {
    private static let statusLabels: [String: String] = [
        "ordered": "Ordered",
        "info_received": "Label created",
        "in_transit": "In transit",
        "out_for_delivery": "Out for delivery",
        "attempt_fail": "Delivery attempted",
        "available_for_pickup": "Ready for pickup",
        "delivered": "Delivered",
        "exception": "Exception",
        "returned": "Returned",
        "expired": "Expired",
        "cancelled": "Cancelled"
    ]

    private static let attention: Set<String> = ["exception", "attempt_fail", "returned", "expired", "cancelled"]

    private static let ownSpelling: [String: String] = [
        "arrowxl": "ArrowXL",
        "auspost": "Australia Post",
        "fedex": "FedEx",
        "inpost": "InPost",
        "lasership": "LaserShip",
        "ontrac": "OnTrac",
        "postnl": "PostNL",
        "postnord": "PostNord",
        "yunexpress": "YunExpress"
    ]

    private static let inCapitals: Set<String> = Set(
        "4px apc brt cdek cj cne ctt dhl dpd dsv dtdc dx gls nz pep sapo sf tnt ups usps".split(separator: " ").map(String.init)
    )

    enum Tone: Equatable {
        case attention
        case done
        case normal
    }

    static func status(_ raw: String) -> String {
        if let label = statusLabels[raw] { return label }
        let spaced = raw.replacingOccurrences(of: "_", with: " ")
        return spaced.prefix(1).uppercased() + spaced.dropFirst()
    }

    static func tone(_ raw: String) -> Tone {
        if attention.contains(raw) { return .attention }
        return raw == "delivered" ? .done : .normal
    }

    static func carrier(_ raw: String) -> String {
        raw.split(whereSeparator: { $0 == "_" || $0.isWhitespace })
            .map { word -> String in
                let low = word.lowercased()
                if inCapitals.contains(low) { return low.uppercased() }
                if let own = ownSpelling[low] { return own }
                return word.prefix(1).uppercased() + word.dropFirst()
            }
            .joined(separator: " ")
    }

    static func title(_ delivery: MxrDelivery) -> String {
        if let merchant = delivery.merchant?.trimmingCharacters(in: .whitespaces), !merchant.isEmpty { return merchant }
        if let carrier = delivery.carrier, !carrier.isEmpty { return Self.carrier(carrier) }
        return "Package"
    }

    static func detail(_ delivery: MxrDelivery) -> String? {
        let title = title(delivery)
        let carrier = delivery.carrier.map(Self.carrier)
        let items = delivery.items.map(\.name).joined(separator: ", ")
        return ModeText.joined([
            items,
            carrier == title ? nil : carrier,
            delivery.order_number.map { "order \($0)" },
            delivery.tracking_number
        ])
    }

    static func eta(_ delivery: MxrDelivery, calendar: Calendar = .current, locale: Locale = .current) -> String? {
        let day = Date.FormatStyle(locale: locale, calendar: calendar, timeZone: calendar.timeZone)
            .weekday(.abbreviated).month(.abbreviated).day()
        let time = Date.FormatStyle(locale: locale, calendar: calendar, timeZone: calendar.timeZone)
            .hour().minute()
        if let delivered = delivery.delivered_at {
            return delivered.formatted(day)
        }
        let from = delivery.eta_from
        let until = delivery.eta_until
        if from == nil && until == nil { return nil }
        let fromHasTime = from.map { $0 > calendar.startOfDay(for: $0) } ?? false
        guard let until else {
            guard let from else { return nil }
            return fromHasTime
                ? "Expected from \(from.formatted(day)), \(from.formatted(time))"
                : "Expected from \(from.formatted(day))"
        }
        let last = until.formatted(day)
        if let from, calendar.startOfDay(for: from) < calendar.startOfDay(for: until) {
            return fromHasTime
                ? "Expected from \(from.formatted(day)), \(from.formatted(time)) to \(last)"
                : "Expected \(from.formatted(day)) to \(last)"
        }
        let parts = calendar.dateComponents([.hour, .minute], from: until)
        if parts.hour == 23 && parts.minute == 59 {
            if let from, fromHasTime { return "Expected \(last), after \(from.formatted(time))" }
            return "Expected \(last)"
        }
        if let from {
            return "Expected \(last), \(from.formatted(time)) to \(until.formatted(time))"
        }
        return "Expected \(last), by \(until.formatted(time))"
    }
}
