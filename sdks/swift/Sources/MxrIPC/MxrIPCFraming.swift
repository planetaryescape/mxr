import Foundation
import MxrCore

public enum MxrIPCFraming {
    public static let headerByteCount = 4

    public static func encodeFrame(_ payload: Data) throws -> Data {
        guard !payload.isEmpty else {
            throw MxrError.framing(message: "IPC frame payload must not be empty.")
        }
        guard payload.count <= MxrProtocol.maxFrameBytes else {
            throw MxrError.framing(
                message: "IPC frame exceeds maximum size of \(MxrProtocol.maxFrameBytes) bytes."
            )
        }
        var length = UInt32(payload.count).bigEndian
        var frame = Data(capacity: headerByteCount + payload.count)
        withUnsafeBytes(of: &length) { frame.append(contentsOf: $0) }
        frame.append(payload)
        return frame
    }

    public static func decodeLengthHeader(_ header: Data) throws -> Int {
        guard header.count == headerByteCount else {
            throw MxrError.framing(message: "Truncated IPC frame header.")
        }
        let length = header.withUnsafeBytes { raw -> UInt32 in
            var value: UInt32 = 0
            withUnsafeMutableBytes(of: &value) { dest in
                dest.copyBytes(from: raw.prefix(headerByteCount))
            }
            return UInt32(bigEndian: value)
        }
        let count = Int(length)
        guard count > 0 else {
            throw MxrError.framing(message: "Received empty IPC frame.")
        }
        guard count <= MxrProtocol.maxFrameBytes else {
            throw MxrError.framing(
                message: "Received IPC frame of \(count) bytes, exceeding limit of \(MxrProtocol.maxFrameBytes)."
            )
        }
        return count
    }
}

public struct MxrIPCFrameDecoder: Sendable {
    private var buffer = Data()

    public init() {}

    public var bufferedByteCount: Int {
        buffer.count
    }

    public mutating func append(_ chunk: Data) {
        if !chunk.isEmpty {
            buffer.append(chunk)
        }
    }

    public mutating func nextFrame() throws -> Data? {
        guard buffer.count >= MxrIPCFraming.headerByteCount else {
            return nil
        }
        let header = Data(buffer.prefix(MxrIPCFraming.headerByteCount))
        let payloadLength = try MxrIPCFraming.decodeLengthHeader(header)
        let totalLength = MxrIPCFraming.headerByteCount + payloadLength
        guard buffer.count >= totalLength else {
            return nil
        }
        let start = buffer.index(buffer.startIndex, offsetBy: MxrIPCFraming.headerByteCount)
        let end = buffer.index(start, offsetBy: payloadLength)
        let payload = Data(buffer[start..<end])
        buffer.removeFirst(totalLength)
        return payload
    }
}
