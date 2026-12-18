import Foundation
import Network
import os

public final class MxrNetworkPath: Sendable {
    private let monitor = NWPathMonitor()
    private let unmetered = OSAllocatedUnfairLock(initialState: false)

    public init() {
        monitor.pathUpdateHandler = { [unmetered] path in
            let value = path.status == .satisfied && !path.isExpensive && !path.isConstrained
            unmetered.withLock { $0 = value }
        }
        monitor.start(queue: DispatchQueue(label: "mxr.network-path", qos: .utility))
    }

    deinit {
        monitor.cancel()
    }

    public var isUnmetered: Bool {
        unmetered.withLock { $0 }
    }
}
