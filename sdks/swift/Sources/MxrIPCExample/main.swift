import Foundation
import MxrCore
import MxrIPC

@main
struct MxrIPCExampleMain {
    static func main() async {
        do {
            let arguments = Array(CommandLine.arguments.dropFirst())
            var socketOverride: String?
            var watchEvents = false
            var limit: UInt32 = 10

            var index = 0
            while index < arguments.count {
                switch arguments[index] {
                case "--socket":
                    if index + 1 < arguments.count {
                        socketOverride = arguments[index + 1]
                        index += 2
                    } else {
                        throw MxrError.transport(message: "Missing value for --socket.")
                    }
                case "--limit":
                    if index + 1 < arguments.count, let parsed = UInt32(arguments[index + 1]) {
                        limit = parsed
                        index += 2
                    } else {
                        throw MxrError.transport(message: "Invalid value for --limit.")
                    }
                case "--watch":
                    watchEvents = true
                    index += 1
                case "--help", "-h":
                    print("Usage: MxrIPCExample [--socket <path>] [--limit <n>] [--watch]")
                    return
                default:
                    throw MxrError.transport(message: "Unknown argument: \(arguments[index])")
                }
            }

            let target: MxrDaemonTarget
            if let socketOverride {
                target = .unixSocket(path: socketOverride)
            } else {
                target = try MxrDaemonDiscovery.resolve()
            }

            let client = try await MxrIPCClient.connect(
                target: target,
                configuration: MxrIPCConfiguration(clientKind: .cli, localReadsOnly: true)
            )
            defer {
                Task { await client.close() }
            }

            let status = try await client.status()
            print("Connected to mxr daemon (protocol \(status.protocol_version), messages: \(status.total_messages))")

            if let workspace = client.workspaceTracker.current {
                print("Workspace: \(workspace.workspace_id) (generation \(workspace.recovery_generation))")
            }

            let accounts = try await client.listAccounts()
            print("Accounts (\(accounts.count)):")
            for account in accounts {
                print("  - \(account.name) <\(account.email)> [\(account.provider_kind)]")
            }

            let envelopes = try await client.listEnvelopes(limit: limit, offset: 0, labelRole: "inbox")
            print("Inbox (\(envelopes.count)):")
            for envelope in envelopes {
                print("  - \(envelope.from.displayName): \(envelope.subject)")
            }

            if watchEvents {
                print("Watching live events...")
                for await update in await client.events() {
                    switch update {
                    case .connected:
                        print("[event] connected")
                    case .workspace(let workspace):
                        print("[event] workspace \(workspace.workspace_id)")
                    case .event(_, let event):
                        print("[event] \(event.event)")
                    case .lagged(let skipped):
                        print("[event] lagged skipped=\(skipped)")
                    case .resetRequired(_, let reason):
                        print("[event] reset \(reason ?? "")")
                    case .selectionChanged:
                        print("[event] selection changed")
                        return
                    case .disconnected(let error):
                        print("[event] disconnected: \(error?.localizedDescription ?? "closed")")
                        return
                    }
                }
            }
        } catch {
            let line = "MxrIPCExample error: \(error.localizedDescription)\n"
            FileHandle.standardError.write(Data(line.utf8))
            exit(1)
        }
    }
}
