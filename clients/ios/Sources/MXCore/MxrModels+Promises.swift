import Foundation

public struct MxrCommitment: Codable, Sendable, Identifiable, Hashable {
    public let id: String
    public let account_id: String
    public let email: String
    public let thread_id: String
    public let direction: String
    public let status: String
    public let who_owes: String
    public let what: String
    public let by_when: Date?
    public let date_unverified: Bool
    public let evidence_msg_id: String
    public let extracted_at: Date

    public init(
        id: String,
        account_id: String,
        email: String,
        thread_id: String,
        direction: String,
        status: String,
        who_owes: String,
        what: String,
        by_when: Date? = nil,
        date_unverified: Bool = false,
        evidence_msg_id: String,
        extracted_at: Date
    ) {
        self.id = id
        self.account_id = account_id
        self.email = email
        self.thread_id = thread_id
        self.direction = direction
        self.status = status
        self.who_owes = who_owes
        self.what = what
        self.by_when = by_when
        self.date_unverified = date_unverified
        self.evidence_msg_id = evidence_msg_id
        self.extracted_at = extracted_at
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        account_id = try c.decode(String.self, forKey: .account_id)
        email = try c.decodeIfPresent(String.self, forKey: .email) ?? ""
        thread_id = try c.decode(String.self, forKey: .thread_id)
        direction = try c.decode(String.self, forKey: .direction)
        status = try c.decode(String.self, forKey: .status)
        who_owes = try c.decodeIfPresent(String.self, forKey: .who_owes) ?? ""
        what = try c.decode(String.self, forKey: .what)
        by_when = try c.decodeIfPresent(Date.self, forKey: .by_when)
        date_unverified = try c.decodeIfPresent(Bool.self, forKey: .date_unverified) ?? false
        evidence_msg_id = try c.decode(String.self, forKey: .evidence_msg_id)
        extracted_at = try c.decode(Date.self, forKey: .extracted_at)
    }

    public var isYours: Bool { direction == "yours" }
}

public struct MxrCommitmentList: Codable, Sendable {
    public let commitments: [MxrCommitment]
}
