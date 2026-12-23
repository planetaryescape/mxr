import CryptoKit
import Darwin
import Dispatch
import Foundation
import MxrCore
import MxrIPC
import os
import Testing

private final class MockLoopbackWebSocketServer: @unchecked Sendable {
    let port: UInt16
    private let listenFD: Int32
    private let stopped = OSAllocatedUnfairLock(initialState: false)
    private let queue = DispatchQueue(label: "xyz.planetaryescape.mxr.test.wsserver", attributes: .concurrent)
    let capturedAuthHeader = OSAllocatedUnfairLock<String?>(initialState: nil)

    init() throws {
        let fd = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw MxrError.transport(message: "socket failed") }
        var yes: Int32 = 1
        _ = Darwin.setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_in()
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_addr.s_addr = inet_addr("127.0.0.1")
        addr.sin_port = 0

        let bound = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.bind(fd, sockPtr, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bound == 0, Darwin.listen(fd, 4) == 0 else {
            _ = Darwin.close(fd)
            throw MxrError.transport(message: "bind/listen failed")
        }

        var assigned = sockaddr_in()
        var len = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &assigned) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.getsockname(fd, sockPtr, &len)
            }
        }
        self.port = UInt16(bigEndian: assigned.sin_port)
        self.listenFD = fd
        startAcceptLoop()
    }

    deinit {
        stop()
    }

    func stop() {
        let shouldClose = stopped.withLock { flag -> Bool in
            if flag { return false }
            flag = true
            return true
        }
        guard shouldClose else { return }
        _ = Darwin.shutdown(listenFD, SHUT_RDWR)
        _ = Darwin.close(listenFD)
    }

    private func startAcceptLoop() {
        queue.async { [weak self] in
            guard let self else { return }
            while !self.stopped.withLock({ $0 }) {
                let clientFD = Darwin.accept(self.listenFD, nil, nil)
                if clientFD < 0 { break }
                self.queue.async {
                    self.serve(fd: clientFD)
                }
            }
        }
    }

    private func serve(fd: Int32) {
        defer { _ = Darwin.close(fd) }
        var noSigPipe: Int32 = 1
        _ = Darwin.setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))

        guard let requestHeader = readHTTPHeader(fd: fd) else { return }
        let lines = requestHeader.components(separatedBy: "\r\n")
        var wsKey: String?
        for line in lines {
            if line.lowercased().hasPrefix("sec-websocket-key:") {
                wsKey = line.dropFirst("sec-websocket-key:".count).trimmingCharacters(in: .whitespaces)
            }
            if line.lowercased().hasPrefix("authorization:") {
                let value = line.dropFirst("authorization:".count).trimmingCharacters(in: .whitespaces)
                capturedAuthHeader.withLock { $0 = value }
            }
        }
        guard let wsKey else { return }
        let acceptDigest = Insecure.SHA1.hash(data: Data((wsKey + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").utf8))
        let acceptValue = Data(acceptDigest).base64EncodedString()
        let response =
            "HTTP/1.1 101 Switching Protocols\r\n" +
            "Upgrade: websocket\r\n" +
            "Connection: Upgrade\r\n" +
            "Sec-WebSocket-Accept: \(acceptValue)\r\n" +
            "\(MxrProtocol.declarationPipeliningHeader): 1\r\n\r\n"
        guard writeAll(fd: fd, data: Data(response.utf8)) else { return }

        var frameDecoder = MxrIPCFrameDecoder()
        let jsonDecoder = MxrJSON.makeDecoder()
        let jsonEncoder = MxrJSON.makeEncoder()

        while !stopped.withLock({ $0 }) {
            guard let wsPayload = readWSBinaryFrame(fd: fd) else { break }
            frameDecoder.append(wsPayload)
            while let rawIPC = try? frameDecoder.nextFrame() {
                guard let message = try? jsonDecoder.decode(MxrIPCMessage.self, from: rawIPC),
                      case .request(let request) = message.payload else {
                    return
                }
                let replyData: MxrIPCResponseData
                switch request {
                case .declareClient:
                    replyData = .ack
                case .getDaemonIdentity:
                    replyData = .daemonIdentity(MxrIPCDaemonIdentity(
                        protocol_version: MxrProtocol.currentVersion,
                        daemon_version: "0.6.365",
                        daemon_build_id: "wss-test",
                        daemon_pid: 42
                    ))
                case .getArchiveWorkspace:
                    replyData = .archiveWorkspace(MxrWorkspaceIdentity(workspace_id: "ws-wss", recovery_generation: "g9"))
                case .ping:
                    replyData = .pong
                default:
                    replyData = .ack
                }
                let reply = MxrIPCMessage(id: message.id, source: .daemon, payload: .response(.ok(replyData)))
                guard let encodedReply = try? jsonEncoder.encode(reply),
                      let framedReply = try? MxrIPCFraming.encodeFrame(encodedReply) else {
                    return
                }
                let splitPoint = min(3, framedReply.count)
                guard writeWSBinaryFrame(fd: fd, payload: Data(framedReply.prefix(splitPoint))),
                      writeWSBinaryFrame(fd: fd, payload: Data(framedReply.dropFirst(splitPoint))) else {
                    return
                }
            }
        }
    }

    private func readHTTPHeader(fd: Int32) -> String? {
        var buffer = Data()
        let terminator = Data("\r\n\r\n".utf8)
        var byte = [UInt8](repeating: 0, count: 1)
        while buffer.count < 16384 {
            let n = Darwin.read(fd, &byte, 1)
            if n <= 0 { return nil }
            buffer.append(byte[0])
            if buffer.suffix(4) == terminator {
                return String(data: buffer, encoding: .utf8)
            }
        }
        return nil
    }

    private func readExact(fd: Int32, count: Int) -> Data? {
        var data = Data(count: count)
        var offset = 0
        let ok = data.withUnsafeMutableBytes { raw -> Bool in
            guard let base = raw.baseAddress else { return false }
            while offset < count {
                let n = Darwin.read(fd, base.advanced(by: offset), count - offset)
                if n <= 0 { return false }
                offset += n
            }
            return true
        }
        return ok ? data : nil
    }

    private func readWSBinaryFrame(fd: Int32) -> Data? {
        guard let head = readExact(fd: fd, count: 2) else { return nil }
        let opcode = head[0] & 0x0F
        if opcode == 0x8 { return nil }
        let masked = (head[1] & 0x80) != 0
        var length = UInt64(head[1] & 0x7F)
        if length == 126 {
            guard let ext = readExact(fd: fd, count: 2) else { return nil }
            length = (UInt64(ext[0]) << 8) | UInt64(ext[1])
        } else if length == 127 {
            guard let ext = readExact(fd: fd, count: 8) else { return nil }
            length = ext.reduce(0) { ($0 << 8) | UInt64($1) }
        }
        var maskKey = Data()
        if masked {
            guard let key = readExact(fd: fd, count: 4) else { return nil }
            maskKey = key
        }
        guard var payload = readExact(fd: fd, count: Int(length)) else { return nil }
        if masked {
            for index in 0..<payload.count {
                payload[index] ^= maskKey[index % 4]
            }
        }
        return payload
    }

    private func writeWSBinaryFrame(fd: Int32, payload: Data) -> Bool {
        var frame = Data([0x82])
        if payload.count < 126 {
            frame.append(UInt8(payload.count))
        } else if payload.count <= Int(UInt16.max) {
            frame.append(126)
            var len = UInt16(payload.count).bigEndian
            withUnsafeBytes(of: &len) { frame.append(contentsOf: $0) }
        } else {
            frame.append(127)
            var len = UInt64(payload.count).bigEndian
            withUnsafeBytes(of: &len) { frame.append(contentsOf: $0) }
        }
        frame.append(payload)
        return writeAll(fd: fd, data: frame)
    }

    private func writeAll(fd: Int32, data: Data) -> Bool {
        data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return false }
            var written = 0
            while written < raw.count {
                let n = Darwin.write(fd, base.advanced(by: written), raw.count - written)
                if n <= 0 { return false }
                written += n
            }
            return true
        }
    }
}

struct MxrWSSIPCTransportTests {
    @Test func validatesOriginStrictness() throws {
        let valid = try MxrWSSIPCTransport.validateEndpointURL(origin: "https://mxr.example.com:8443")
        #expect(valid.normalizedOrigin == "https://mxr.example.com:8443")
        #expect(valid.websocketURL.absoluteString == "wss://mxr.example.com:8443/api/v1/remote/ipc")

        #expect(throws: MxrError.invalidURL) {
            _ = try MxrWSSIPCTransport.validateEndpointURL(origin: "https://user:pass@mxr.example.com")
        }
        #expect(throws: MxrError.invalidURL) {
            _ = try MxrWSSIPCTransport.validateEndpointURL(origin: "https://mxr.example.com/extra")
        }
        #expect(throws: MxrError.invalidURL) {
            _ = try MxrWSSIPCTransport.validateEndpointURL(origin: "http://mxr.example.com")
        }
        #expect(throws: MxrError.invalidURL) {
            _ = try MxrWSSIPCTransport.validateEndpointURL(origin: "http://127.0.0.1:8080", allowInsecureLoopback: false)
        }
    }

    @Test func binaryWebSocketReassemblesSplitIPCFramesAndCompletesHandshake() async throws {
        let server = try MockLoopbackWebSocketServer()
        defer { server.stop() }

        let secret = String(repeating: "a", count: 64)
        let client = try await MxrIPCClient.connect(
            target: .pairedRemote(
                origin: "http://127.0.0.1:\(server.port)",
                clientID: "mac-client",
                secret: secret,
                allowInsecureLoopback: true
            )
        )
        defer { Task { await client.close() } }

        #expect(server.capturedAuthHeader.withLock { $0 } == "Bearer mac-client:\(secret)")
        #expect(client.workspaceTracker.current == MxrWorkspaceIdentity(workspace_id: "ws-wss", recovery_generation: "g9"))
        try await client.ping()
    }
}
