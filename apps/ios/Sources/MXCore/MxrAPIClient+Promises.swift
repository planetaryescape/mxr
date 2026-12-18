import Foundation

extension MxrAPIClient {
    public func fetchCommitments(accountID: String, status: String) async throws -> [MxrCommitment] {
        let env: MxrCommitmentList = try await get(
            "/api/v1/mail/commitments",
            query: [
                URLQueryItem(name: "account_id", value: accountID),
                URLQueryItem(name: "status", value: status)
            ]
        )
        return env.commitments
    }

    public func resolveCommitment(id: String) async throws {
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post(segments: ["api", "v1", "mail", "commitments", id, "resolve"], body: MxrEmptyBody())
    }

    public func reopenCommitment(id: String) async throws {
        struct Resp: Decodable { let kind: String? }
        let _: Resp = try await post(segments: ["api", "v1", "mail", "commitments", id, "reopen"], body: MxrEmptyBody())
    }
}
