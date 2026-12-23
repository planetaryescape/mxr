import Darwin
import Dispatch
import Foundation
import MxrCore
import os

public final class MxrUnixSocketTransport: MxrIPCFrameTransport, @unchecked Sendable {
    private struct DescriptorState {
        var fd: Int32
        var closed: Bool = false
        var activeOperations: Int = 0
    }

    public let path: String
    public var description: String { "unix://\(path)" }
    public var authToken: String? { nil }
    public var pipelinesDeclaration: Bool { false }

    private let stateLock: OSAllocatedUnfairLock<DescriptorState>
    private let readQueue: DispatchQueue
    private let writeQueue: DispatchQueue

    private init(path: String, fd: Int32) {
        self.path = path
        self.stateLock = OSAllocatedUnfairLock(initialState: DescriptorState(fd: fd))
        self.readQueue = DispatchQueue(label: "xyz.planetaryescape.mxr.ipc.unix.read.\(fd)")
        self.writeQueue = DispatchQueue(label: "xyz.planetaryescape.mxr.ipc.unix.write.\(fd)")
    }

    deinit {
        let fdToClose: Int32 = stateLock.withLock { state in
            state.closed = true
            guard state.fd >= 0, state.activeOperations == 0 else { return -1 }
            let fd = state.fd
            state.fd = -1
            return fd
        }
        if fdToClose >= 0 {
            _ = Darwin.close(fdToClose)
        }
    }

    public static func connect(path: String) async throws -> MxrUnixSocketTransport {
        try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                do {
                    let transport = try openSync(path: path)
                    continuation.resume(returning: transport)
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    private static func openSync(path: String) throws -> MxrUnixSocketTransport {
        let fd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else {
            throw MxrError.transport(message: "Failed to create Unix socket: \(posixErrorString(errno))")
        }

        var noSigPipe: Int32 = 1
        _ = Darwin.setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let pathBytes = Array(path.utf8)
        let maxPathLen = MemoryLayout.size(ofValue: addr.sun_path)
        guard pathBytes.count < maxPathLen else {
            _ = Darwin.close(fd)
            throw MxrError.transport(message: "Unix socket path is too long: \(path)")
        }

        withUnsafeMutableBytes(of: &addr.sun_path) { raw in
            raw.initializeMemory(as: UInt8.self, repeating: 0)
            for (index, byte) in pathBytes.enumerated() {
                raw[index] = byte
            }
        }

        let addrLen = socklen_t(MemoryLayout.offset(of: \sockaddr_un.sun_path)! + pathBytes.count + 1)
        let connected = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.connect(fd, sockPtr, addrLen)
            }
        }
        guard connected == 0 else {
            let code = errno
            _ = Darwin.close(fd)
            throw MxrError.unreachable(host: path, detail: posixErrorString(code))
        }

        return MxrUnixSocketTransport(path: path, fd: fd)
    }

    public func sendFrame(_ payload: Data) async throws {
        let frame = try MxrIPCFraming.encodeFrame(payload)
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            writeQueue.async {
                guard let fd = self.acquireDescriptor() else {
                    continuation.resume(throwing: MxrError.transport(message: "Unix socket is closed."))
                    return
                }
                defer { self.releaseDescriptor() }
                do {
                    try Self.writeAll(fd: fd, data: frame)
                    continuation.resume()
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    public func receiveFrame() async throws -> Data {
        return try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Data, Error>) in
            readQueue.async {
                guard let fd = self.acquireDescriptor() else {
                    continuation.resume(throwing: MxrError.transport(message: "Unix socket is closed."))
                    return
                }
                defer { self.releaseDescriptor() }
                do {
                    let header = try Self.readExact(fd: fd, count: MxrIPCFraming.headerByteCount)
                    let length = try MxrIPCFraming.decodeLengthHeader(header)
                    let payload = try Self.readExact(fd: fd, count: length)
                    continuation.resume(returning: payload)
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    public func close() async {
        let (fdToShutdown, fdToClose): (Int32, Int32) = stateLock.withLock { state in
            state.closed = true
            guard state.fd >= 0 else { return (-1, -1) }
            let fd = state.fd
            if state.activeOperations == 0 {
                state.fd = -1
                return (fd, fd)
            }
            return (fd, -1)
        }
        if fdToShutdown >= 0 {
            _ = Darwin.shutdown(fdToShutdown, SHUT_RDWR)
        }
        if fdToClose >= 0 {
            _ = Darwin.close(fdToClose)
        }
    }

    private func acquireDescriptor() -> Int32? {
        stateLock.withLock { state in
            guard !state.closed, state.fd >= 0 else { return nil }
            state.activeOperations += 1
            return state.fd
        }
    }

    private func releaseDescriptor() {
        let fdToClose: Int32 = stateLock.withLock { state in
            state.activeOperations -= 1
            guard state.closed, state.activeOperations == 0, state.fd >= 0 else { return -1 }
            let fd = state.fd
            state.fd = -1
            return fd
        }
        if fdToClose >= 0 {
            _ = Darwin.close(fdToClose)
        }
    }

    private static func writeAll(fd: Int32, data: Data) throws {
        try data.withUnsafeBytes { rawBuffer in
            guard let baseAddress = rawBuffer.baseAddress else { return }
            var totalWritten = 0
            while totalWritten < rawBuffer.count {
                let written = Darwin.write(
                    fd,
                    baseAddress.advanced(by: totalWritten),
                    rawBuffer.count - totalWritten
                )
                if written < 0 {
                    if errno == EINTR {
                        continue
                    }
                    throw MxrError.transport(message: "Unix socket write failed: \(posixErrorString(errno))")
                }
                if written == 0 {
                    throw MxrError.transport(message: "Unix socket closed during write.")
                }
                totalWritten += written
            }
        }
    }

    private static func readExact(fd: Int32, count: Int) throws -> Data {
        var buffer = Data(count: count)
        var totalRead = 0
        try buffer.withUnsafeMutableBytes { rawBuffer in
            guard let baseAddress = rawBuffer.baseAddress else { return }
            while totalRead < count {
                let bytesRead = Darwin.read(
                    fd,
                    baseAddress.advanced(by: totalRead),
                    count - totalRead
                )
                if bytesRead < 0 {
                    if errno == EINTR {
                        continue
                    }
                    throw MxrError.transport(message: "Unix socket read failed: \(posixErrorString(errno))")
                }
                if bytesRead == 0 {
                    throw MxrError.transport(message: "Daemon closed the IPC connection.")
                }
                totalRead += bytesRead
            }
        }
        return buffer
    }

    private static func posixErrorString(_ code: Int32) -> String {
        String(cString: strerror(code))
    }
}
