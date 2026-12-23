import Foundation
import Testing
@testable import Mxr

struct RemoteAdminDecodingTests {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try MxrJSON.makeDecoder().decode(type, from: Data(json.utf8))
    }

    @Test func overviewDecodesUnixTimestampsAndFiltersClosedRows() throws {
        let overview = try decode(MxrRemoteAdminOverview.self, """
        {
          "self_client_id": "phone-1",
          "devices": [
            {"capabilities": ["mail_read", "remote_admin"], "client_id": "phone-1", "name": "iPhone", "created_at": 1700000000, "expires_at": 1900000000, "revoked_at": null},
            {"capabilities": [], "client_id": "old-1", "name": "", "created_at": 1700000000, "expires_at": 1900000000, "revoked_at": 1750000000},
            {"capabilities": ["mail_read"], "client_id": "expired-1", "name": "Old iPad", "created_at": 1600000000, "expires_at": 1650000000}
          ],
          "access_keys": [
            {"capabilities": ["mail_read", "mail_triage"], "client_id": "key-1", "name": "Backup", "created_at": 1700000000, "expires_at": 1900000000, "revoked_at": null}
          ],
          "pairings": [
            {"capabilities": ["mail_read", "mail_send"], "request_id": "pair-1", "name": "Laptop", "challenge": "428 915", "expires_at": 1800000600, "approved": false, "failed_attempts": 0},
            {"capabilities": ["mail_read"], "request_id": "pair-2", "name": "Done", "challenge": "111 222", "expires_at": 1800000600, "approved": true, "failed_attempts": 1}
          ],
          "browser_approvals": [
            {"request_id": "browser-1", "code": "KX7-M2Q", "device_name": "Firefox", "approved": false, "created_at": 1800000000, "expires_at": 1800000600}
          ],
          "passkeys": [
            {"credential_id": "cred-1", "user_id": "user-1", "name": "MacBook", "aaguid": "0000", "device_type": "multi_device", "backed_up": true, "transports": ["internal"], "created_at": 1700000000, "last_used_at": null}
          ]
        }
        """)
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        #expect(overview.self_client_id == "phone-1")
        #expect(overview.activeDevices(at: now).map(\.client_id) == ["phone-1"])
        #expect(overview.activeKeys(at: now).map(\.client_id) == ["key-1"])
        #expect(overview.openPairings(at: now).map(\.request_id) == ["pair-1"])
        #expect(overview.openPairings(at: now).first?.challenge == "428 915")
        #expect(overview.openBrowserApprovals(at: now).first?.code == "KX7-M2Q")
        #expect(overview.passkeys.first?.lastUsedAt == nil)
        #expect(overview.devices[0].createdAt == Date(timeIntervalSince1970: 1_700_000_000))
        #expect(overview.devices[1].displayName == "old-1")
    }

    @Test func overviewToleratesMissingSections() throws {
        let overview = try decode(MxrRemoteAdminOverview.self, #"{"self_client_id": null}"#)
        #expect(overview.self_client_id == nil)
        #expect(overview.devices.isEmpty)
        #expect(overview.passkeys.isEmpty)
    }

    @Test func createdKeyAndScanSummaryDecode() throws {
        let created = try decode(MxrCreatedAccessKey.self, """
        {"client": {"capabilities": ["mail_read"], "client_id": "key-2", "name": "Script", "created_at": 1700000000, "expires_at": 1900000000, "revoked_at": null},
         "access_key": "key-2:abc"}
        """)
        #expect(created.client.client_id == "key-2")
        #expect(created.access_key == "key-2:abc")

        let scan = try decode(MxrDeliveryScanEnvelope.self, """
        {"summary": {"scanned": 40, "created": 2, "updated": 1, "shortlisted": 3, "model_calls": 0, "dry_run": true}}
        """)
        #expect(scan.summary == MxrDeliveryScanSummary(scanned: 40, created: 2, updated: 1, shortlisted: 3, model_calls: 0, dry_run: true))
        #expect(DeliveryScanText.result(scan.summary) == "Added 2 deliveries, updated 1")
    }
}

struct RemotePermissionTests {
    private let decoder = MxrJSON.makeDecoder()

    @Test func grantRequiredForbiddenKeepsCapabilityAndCommand() throws {
        let body = Data("""
        {"error": "Remote operation `RedactActivity` needs a host-approved grant this connection lacks",
         "code": "remote_grant_required",
         "details": {"operation": "RedactActivity", "missing_capabilities": ["mail_triage"], "client_id": "phone-1",
                     "grant_command": "mxr serve clients grant phone-1 --allow-triage --confirm"}}
        """.utf8)
        let permission = try #require(MxrPermissionRequired.parse(status: 403, data: body, decoder: decoder))
        #expect(permission.capability == "mail_triage")
        #expect(permission.plainName == "Triage")
        #expect(permission.operation == "RedactActivity")
        #expect(permission.command(clientID: "other") == "mxr serve clients grant phone-1 --allow-triage --confirm")
        #expect(MxrAPIError.permissionRequired(permission).errorDescription == permission.message)
    }

    @Test func otherForbiddenResponsesAreNotPermissionErrors() {
        let hostOnly = Data(#"{"error": "ExportActivity runs only on the host", "code": "remote_authority_denied"}"#.utf8)
        #expect(MxrPermissionRequired.parse(status: 403, data: hostOnly, decoder: decoder) == nil)
        let refused = Data(#"{"error": "cannot revoke the connection in use", "code": "remote_admin_refused"}"#.utf8)
        #expect(MxrPermissionRequired.parse(status: 403, data: refused, decoder: decoder) == nil)
        let wrongStatus = Data(#"{"error": "x", "code": "remote_grant_required"}"#.utf8)
        #expect(MxrPermissionRequired.parse(status: 409, data: wrongStatus, decoder: decoder) == nil)
    }

    @Test func missingCommandFallsBackToStoredClientID() {
        let permission = MxrPermissionRequired(capability: "remote_admin", grantCommand: nil, message: "")
        #expect(permission.command(clientID: "phone-9") == "mxr serve clients grant phone-9 --allow-admin --confirm")
        #expect(permission.command(clientID: nil) == "mxr serve clients grant <client-id> --allow-admin --confirm")
        #expect(permission.plainName == "Manage this computer")
    }

    @Test func plainNamesMatchSettings() {
        #expect(MxrRemoteCapability.plainName("mail_read") == "Read")
        #expect(MxrRemoteCapability.plainName("mail_send") == "Send")
        #expect(MxrRemoteCapability.plainName("mail_ai") == "Drafts and summaries")
    }

    @Test func settingsProblemShowsTheGrantCommand() {
        let permission = MxrPermissionRequired(
            capability: "mail_triage",
            grantCommand: "mxr serve clients grant phone-1 --allow-triage --confirm",
            message: "needs a host-approved grant"
        )
        let problem = SettingsProblem(MxrAPIError.permissionRequired(permission), doing: "remove this device")
        #expect(problem.title == "This phone does not have permission.")
        #expect(problem.detail.contains("mxr serve clients grant phone-1 --allow-triage --confirm"))
    }
}

struct AccessKeyCapabilityTests {
    @Test func choicesAreLimitedToThePhonesOwnMailGrants() {
        let own = ["mail_read", "mail_triage", "remote_admin"]
        #expect(MxrRemoteCapability.keyCreationChoices(own: own) == ["mail_read", "mail_triage"])
        #expect(MxrRemoteCapability.keyCreationChoices(own: MxrRemoteCapability.mailOrder + ["remote_admin"]) == MxrRemoteCapability.mailOrder)
    }

    @Test func requestAlwaysReadsAndNeverAsksForMoreThanThePhoneHas() {
        let own = ["mail_read", "mail_triage", "remote_admin"]
        let request = MxrRemoteCapability.keyCreationRequest(selected: ["mail_send", "mail_triage", "remote_admin"], own: own)
        #expect(request == ["mail_read", "mail_triage"])
        #expect(MxrRemoteCapability.keyCreationRequest(selected: [], own: own) == ["mail_read"])
        #expect(!request.contains("remote_admin"))
    }

    @Test func browserApprovalNeedsEveryMailGrant() {
        #expect(MxrRemoteCapability.canApproveBrowserSignIn(own: MxrRemoteCapability.mailOrder))
        #expect(!MxrRemoteCapability.canApproveBrowserSignIn(own: ["mail_read", "mail_send", "mail_triage", "remote_admin"]))
    }
}
