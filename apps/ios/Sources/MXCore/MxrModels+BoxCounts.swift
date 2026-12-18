import Foundation

public struct MxrBoxCounts: Codable, Sendable, Equatable {
    public let accountID: String?
    public let owed: Int?
    public let promises: Int?
    public let deliveries: Int?

    public init(accountID: String?, owed: Int?, promises: Int?, deliveries: Int?) {
        self.accountID = accountID
        self.owed = owed
        self.promises = promises
        self.deliveries = deliveries
    }

    public func merged(over previous: MxrBoxCounts?) -> MxrBoxCounts {
        guard let previous, previous.accountID == accountID else { return self }
        return MxrBoxCounts(
            accountID: accountID,
            owed: owed ?? previous.owed,
            promises: promises ?? previous.promises,
            deliveries: deliveries ?? previous.deliveries
        )
    }

    public func count(_ box: String, accountID scope: String?) -> Int? {
        guard scope == accountID else { return nil }
        switch box {
        case "owed": return owed
        case "promises": return promises
        case "deliveries": return deliveries
        default: return nil
        }
    }
}
