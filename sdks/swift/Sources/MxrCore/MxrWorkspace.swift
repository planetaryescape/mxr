import Foundation
import os

public struct MxrWorkspaceIdentity: Codable, Sendable, Equatable, Hashable {
    public let workspace_id: String
    public let recovery_generation: String

    public init(workspace_id: String, recovery_generation: String) {
        self.workspace_id = workspace_id
        self.recovery_generation = recovery_generation
    }

    public var workspaceID: String { workspace_id }
    public var recoveryGeneration: String { recovery_generation }

    public var headerJSON: String? {
        let trimmedID = workspace_id.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedGen = recovery_generation.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedID.isEmpty, !trimmedGen.isEmpty else { return nil }
        let payload: [String: String] = [
            "workspace_id": trimmedID,
            "recovery_generation": trimmedGen
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys]),
              let text = String(data: data, encoding: .utf8) else {
            return nil
        }
        return text
    }

    public static func parseHeader(_ raw: String?) throws -> MxrWorkspaceIdentity? {
        guard let raw else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let data = trimmed.data(using: .utf8) else {
            throw MxrError.decoding(message: "Invalid X-Mxr-Workspace header.")
        }
        let decoded: MxrWorkspaceIdentity
        do {
            decoded = try JSONDecoder().decode(MxrWorkspaceIdentity.self, from: data)
        } catch {
            throw MxrError.decoding(message: "Invalid X-Mxr-Workspace header: \(error.localizedDescription)")
        }
        let wid = decoded.workspace_id.trimmingCharacters(in: .whitespacesAndNewlines)
        let gen = decoded.recovery_generation.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !wid.isEmpty, !gen.isEmpty else {
            throw MxrError.decoding(message: "Empty X-Mxr-Workspace header.")
        }
        return MxrWorkspaceIdentity(workspace_id: wid, recovery_generation: gen)
    }
}

public final class MxrWorkspaceTracker: Sendable {
    private struct State: Sendable {
        var current: MxrWorkspaceIdentity?
        var generation: UInt64
        var listeners: [UUID: @Sendable (MxrWorkspaceIdentity) -> Void]
    }

    private let state: OSAllocatedUnfairLock<State>

    public init(initial: MxrWorkspaceIdentity? = nil) {
        self.state = OSAllocatedUnfairLock(
            initialState: State(current: initial, generation: 0, listeners: [:])
        )
    }

    public var current: MxrWorkspaceIdentity? {
        state.withLock { $0.current }
    }

    public var generation: UInt64 {
        state.withLock { $0.generation }
    }

    @discardableResult
    public func observe(_ workspace: MxrWorkspaceIdentity) -> Bool {
        let (changed, callbacks): (Bool, [@Sendable (MxrWorkspaceIdentity) -> Void]) = state.withLock { state in
            let changed = state.current != nil && state.current != workspace
            state.current = workspace
            guard changed else { return (false, []) }
            state.generation &+= 1
            return (true, Array(state.listeners.values))
        }
        for callback in callbacks {
            callback(workspace)
        }
        return changed
    }

    public func reset(to workspace: MxrWorkspaceIdentity? = nil) {
        state.withLock { state in
            let changed = state.current != nil && state.current != workspace
            state.current = workspace
            if changed {
                state.generation &+= 1
            }
        }
    }

    @discardableResult
    public func subscribe(
        _ listener: @escaping @Sendable (MxrWorkspaceIdentity) -> Void
    ) -> @Sendable () -> Void {
        let id = UUID()
        state.withLock { $0.listeners[id] = listener }
        return { [weak self] in
            self?.state.withLock { _ = $0.listeners.removeValue(forKey: id) }
        }
    }
}
