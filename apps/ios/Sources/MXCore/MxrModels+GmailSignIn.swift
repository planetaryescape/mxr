import Foundation

extension MxrAccountConfigInput {
    public static func gmail(email: String, isDefault: Bool) -> MxrAccountConfigInput {
        let safe = email.isEmpty ? "gmail" : email
        return MxrAccountConfigInput(
            key: "gmail-\(safe)",
            name: safe,
            email: safe,
            enabled: true,
            is_default: isDefault,
            sync: .object([
                "type": .string("gmail"),
                "credential_source": .string("bundled"),
                "client_id": .string(""),
                "client_secret": .null,
                "token_ref": .string("gmail-\(tokenRefSegment(safe))")
            ]),
            send: .object(["type": .string("gmail")])
        )
    }

    public var isGmail: Bool {
        sync?["type"]?.stringValue == "gmail"
    }
}
