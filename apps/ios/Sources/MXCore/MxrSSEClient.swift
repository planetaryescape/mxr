import Foundation
import MxrCore
import MxrHTTP

public enum MxrStreamUpdate: Sendable {
    case connected
    case event(cursor: String?, event: MxrDaemonEvent)
    case resetRequired
    case disconnected(Error?)
}

public actor MxrSSEClient {
    private let stream: MxrSSEStream

    public init(apiClient: MxrAPIClient) {
        self.stream = MxrSSEStream(client: apiClient.sdkClient)
    }

    public func currentCursor() async -> String? {
        await stream.currentCursor()
    }

    public func start(onUpdate: @escaping @Sendable (MxrStreamUpdate) async -> Void) async {
        await stream.start { update in
            switch update {
            case .connected:
                await onUpdate(.connected)
            case .workspace:
                break
            case .event(let cursor, let liveEvent):
                await onUpdate(.event(cursor: cursor, event: MxrDaemonEvent(liveEvent: liveEvent)))
            case .lagged, .resetRequired:
                await onUpdate(.resetRequired)
            case .selectionChanged:
                await onUpdate(.disconnected(MxrAPIError.workspaceConflict("The server connection changed.")))
            case .disconnected(let error):
                await onUpdate(.disconnected(error.map(MxrAPIError.init(sdkError:))))
            }
        }
    }

    public func stop() async {
        await stream.stop()
    }
}
