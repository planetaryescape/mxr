import Foundation

private extension KeyedDecodingContainer {
    func lenient<T: Decodable>(_ type: T.Type, _ key: Key, _ fallback: T) -> T {
        (try? decodeIfPresent(type, forKey: key)) ?? fallback
    }

    func optional<T: Decodable>(_ type: T.Type, _ key: Key) -> T? {
        (try? decodeIfPresent(type, forKey: key)) ?? nil
    }
}

public enum MxrSemanticProfile: String, CaseIterable, Sendable, Identifiable {
    case bgeSmall = "bge-small-en-v1.5"
    case multilingualSmall = "multilingual-e5-small"
    case bgeM3 = "bge-m3"

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .bgeSmall: "English, small"
        case .multilingualSmall: "Many languages, small"
        case .bgeM3: "Many languages, large"
        }
    }
}

public struct MxrSemanticProfileRecord: Decodable, Sendable, Equatable, Identifiable {
    public let profile: String
    public let backend: String
    public let dimensions: UInt32
    public let status: String
    public let progress_completed: UInt64
    public let progress_total: UInt64
    public let last_error: String?

    public var id: String { profile }

    enum CodingKeys: String, CodingKey {
        case profile, backend, dimensions, status, progress_completed, progress_total, last_error
    }

    public init(
        profile: String,
        backend: String = "",
        dimensions: UInt32 = 0,
        status: String,
        progress_completed: UInt64 = 0,
        progress_total: UInt64 = 0,
        last_error: String? = nil
    ) {
        self.profile = profile
        self.backend = backend
        self.dimensions = dimensions
        self.status = status
        self.progress_completed = progress_completed
        self.progress_total = progress_total
        self.last_error = last_error
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        profile = try c.decode(String.self, forKey: .profile)
        backend = c.lenient(String.self, .backend, "")
        dimensions = c.lenient(UInt32.self, .dimensions, 0)
        status = c.lenient(String.self, .status, "pending")
        progress_completed = c.lenient(UInt64.self, .progress_completed, 0)
        progress_total = c.lenient(UInt64.self, .progress_total, 0)
        last_error = c.optional(String.self, .last_error).flatMap { $0.isEmpty ? nil : $0 }
    }

    public var statusLabel: String {
        switch status {
        case "ready": "Ready"
        case "indexing": "Indexing"
        case "error": "Failed"
        default: "Waiting"
        }
    }

    public var progressLine: String {
        let done = progress_completed.formatted()
        let total = progress_total.formatted()
        return "\(statusLabel) · \(done) of \(total) indexed"
    }
}

public struct MxrSemanticSnapshot: Decodable, Sendable, Equatable {
    public let enabled: Bool
    public let active_profile: String
    public let profiles: [MxrSemanticProfileRecord]
    public let queue_depth: UInt32
    public let in_flight: UInt32
    public let power_saving: String?

    private struct Runtime: Decodable {
        let queue_depth: UInt32?
        let in_flight: UInt32?
        let power_saving: String?
    }

    enum CodingKeys: String, CodingKey { case enabled, active_profile, profiles, runtime }

    public init(enabled: Bool, active_profile: String, profiles: [MxrSemanticProfileRecord], queue_depth: UInt32 = 0, in_flight: UInt32 = 0, power_saving: String? = nil) {
        self.enabled = enabled
        self.active_profile = active_profile
        self.profiles = profiles
        self.queue_depth = queue_depth
        self.in_flight = in_flight
        self.power_saving = power_saving
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        enabled = c.lenient(Bool.self, .enabled, false)
        active_profile = c.lenient(String.self, .active_profile, MxrSemanticProfile.bgeSmall.rawValue)
        profiles = c.lenient([MxrSemanticProfileRecord].self, .profiles, [])
        let runtime = c.optional(Runtime.self, .runtime)
        queue_depth = runtime?.queue_depth ?? 0
        in_flight = runtime?.in_flight ?? 0
        power_saving = runtime?.power_saving
    }

    public var powerSavingLine: String? {
        switch power_saving {
        case "slower": "Slower while the computer runs on its battery."
        case "paused": "Paused until the computer is plugged in, because its battery is low."
        default: nil
        }
    }

    public func record(for profile: MxrSemanticProfile) -> MxrSemanticProfileRecord? {
        profiles.first { $0.profile == profile.rawValue }
    }

    public var activeRecord: MxrSemanticProfileRecord? {
        profiles.first { $0.profile == active_profile }
    }

    public var activeTitle: String {
        MxrSemanticProfile(rawValue: active_profile)?.title ?? active_profile
    }
}

struct MxrSemanticSnapshotEnvelope: Decodable {
    let snapshot: MxrSemanticSnapshot

    enum CodingKeys: String, CodingKey { case status, snapshot }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        if let status = try c.decodeIfPresent(MxrSemanticSnapshot.self, forKey: .status) {
            snapshot = status
        } else {
            snapshot = try c.decode(MxrSemanticSnapshot.self, forKey: .snapshot)
        }
    }
}

public struct MxrEventCategoriesEnvelope: Decodable, Sendable {
    public let categories: [String]

    enum CodingKeys: String, CodingKey { case categories }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        categories = c.lenient([String].self, .categories, [])
    }
}
