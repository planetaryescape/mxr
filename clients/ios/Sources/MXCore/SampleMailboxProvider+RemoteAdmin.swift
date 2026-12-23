import Foundation

extension SampleMailboxProvider {
    public static let sampleSelfClientID = "sample-this-phone"

    public static func deliveryScanPreview() -> MxrDeliveryScanSummary {
        MxrDeliveryScanSummary(scanned: 214, created: 2, updated: 1, shortlisted: 3, model_calls: 0, dry_run: true)
    }

    public static func remoteAdminOverview(now: Date = Date()) -> MxrRemoteAdminOverview {
        let seconds = Int64(now.timeIntervalSince1970)
        let day: Int64 = 86_400
        let year = 365 * day
        let allMail = MxrRemoteCapability.mailOrder
        return MxrRemoteAdminOverview(
            self_client_id: sampleSelfClientID,
            devices: [
                MxrAdminClient(client_id: sampleSelfClientID, name: "This iPhone", capabilities: allMail + [MxrRemoteCapability.admin], created_at: seconds - 40 * day, expires_at: seconds + year),
                MxrAdminClient(client_id: "sample-ipad", name: "Kitchen iPad", capabilities: [MxrRemoteCapability.read, MxrRemoteCapability.triage], created_at: seconds - 12 * day, expires_at: seconds + year)
            ],
            access_keys: [
                MxrAdminClient(client_id: "sample-key-backup", name: "Backup script", capabilities: [MxrRemoteCapability.read], created_at: seconds - 90 * day, expires_at: seconds + year)
            ],
            pairings: [
                MxrAdminPairing(request_id: "sample-pairing", name: "Work laptop", challenge: "428 915", capabilities: [MxrRemoteCapability.read, MxrRemoteCapability.send], expires_at: seconds + 480, approved: false, failed_attempts: 0)
            ],
            browser_approvals: [
                MxrAdminBrowserApproval(request_id: "sample-browser", code: "KX7-M2Q", device_name: "Firefox on Linux", approved: false, created_at: seconds - 60, expires_at: seconds + 540)
            ],
            passkeys: [
                MxrAdminPasskey(credential_id: "sample-passkey", user_id: "sample-user", name: "MacBook Touch ID", aaguid: "00000000-0000-0000-0000-000000000000", device_type: "multi_device", backed_up: true, transports: ["internal", "hybrid"], created_at: seconds - 30 * day, last_used_at: seconds - 2 * day)
            ]
        )
    }
}
