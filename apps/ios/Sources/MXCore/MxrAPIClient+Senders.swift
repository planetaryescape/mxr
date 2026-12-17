import Foundation

extension MxrAPIClient {
    public func fetchSenderProfile(accountID: String, email: String) async throws -> MxrSenderProfile? {
        let env: MxrSenderProfileEnvelope = try await get(
            "/api/v1/mail/sender",
            query: [
                URLQueryItem(name: "account_id", value: accountID),
                URLQueryItem(name: "email", value: email)
            ]
        )
        return env.profile
    }

    public func resolveCommitment(id: String) async throws {
        struct Empty: Encodable {}
        _ = try await postRawData("/api/v1/mail/commitments/\(id)/resolve", body: Empty())
    }

    public func fetchSubscriptions(accountID: String? = nil) async throws -> [MxrSubscription] {
        var query = [URLQueryItem(name: "limit", value: "100")]
        if let accountID { query.append(URLQueryItem(name: "account", value: accountID)) }
        let env: MxrSubscriptionsEnvelope = try await get("/api/v1/platform/subscriptions", query: query)
        return env.subscriptions
    }

    public func previewUnsubscribe(address: String, accountID: String?) async throws -> MxrUnsubscribePurgeResult {
        struct Body: Encodable {
            let address: String
            let account_id: String?
            let dry_run: Bool
            let archive_on_no_method: Bool
        }
        let response: MxrUnsubscribePurgeResponse = try await post(
            "/api/v1/mail/actions/unsubscribe-purge",
            body: Body(address: address, account_id: accountID, dry_run: true, archive_on_no_method: false)
        )
        guard let result = response.result else {
            throw MxrAPIError.decodingFailed("The server did not return an unsubscribe preview.")
        }
        return result
    }

    public func commitUnsubscribe(
        address: String,
        accountID: String?,
        previewToken: String,
        archive: Bool,
        archiveOnNoMethod: Bool
    ) async throws -> MxrUnsubscribePurgeResult {
        struct Body: Encodable {
            let address: String
            let account_id: String?
            let preview_token: String
            let archive: Bool
            let archive_on_no_method: Bool
        }
        let response: MxrUnsubscribePurgeResponse = try await post(
            "/api/v1/mail/actions/unsubscribe-preview/commit",
            body: Body(
                address: address,
                account_id: accountID,
                preview_token: previewToken,
                archive: archive,
                archive_on_no_method: archiveOnNoMethod
            )
        )
        guard let result = response.result else {
            throw MxrAPIError.decodingFailed("The server did not say what happened.")
        }
        if result.status == "failed" {
            throw MxrAPIError.serverError(status: 200, code: "unsubscribe_failed", message: result.error ?? "The sender did not accept the request.")
        }
        return result
    }
}
