import Foundation

extension MxrAPIClient {
    public func startGmailLoopbackSession(_ config: MxrAccountConfigInput, reauthorize: Bool, redirectPort: UInt16) async throws -> MxrAuthSession {
        struct Body: Encodable {
            let account: MxrAccountConfigInput
            let reauthorize: Bool
            let flow: String
            let redirect_port: UInt16
        }
        let env: MxrAuthSessionEnvelope = try await post(
            "/api/v1/platform/auth/sessions/start",
            body: Body(account: config, reauthorize: reauthorize, flow: "installed", redirect_port: redirectPort)
        )
        return env.session
    }

    public func completeAuthSession(id: String, code: String, state: String) async throws -> MxrAuthSession {
        struct Authorization: Encodable {
            let code: String
            let state: String
        }
        struct Body: Encodable {
            let save_account: Bool
            let authorization: Authorization
        }
        let env: MxrAuthSessionEnvelope = try await post(
            segments: ["api", "v1", "platform", "auth", "sessions", id, "complete"],
            body: Body(save_account: true, authorization: Authorization(code: code, state: state))
        )
        return env.session
    }
}
