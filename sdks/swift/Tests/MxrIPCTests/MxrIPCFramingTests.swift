import Foundation
import MxrCore
import MxrIPC
import Testing

struct MxrIPCFramingTests {
    @Test func encodesAndDecodesSplitAndBatchedFrames() throws {
        let first = Data("{\"id\":1,\"source\":\"human\"}".utf8)
        let second = Data("{\"id\":2,\"source\":\"human\",\"payload\":{\"type\":\"Event\",\"event\":\"MailChanged\"}}".utf8)

        let wireFirst = try MxrIPCFraming.encodeFrame(first)
        let wireSecond = try MxrIPCFraming.encodeFrame(second)
        #expect(wireFirst.count == 4 + first.count)

        var combined = Data()
        combined.append(wireFirst)
        combined.append(wireSecond)

        var decoder = MxrIPCFrameDecoder()
        decoder.append(combined.prefix(2))
        #expect(try decoder.nextFrame() == nil)
        decoder.append(combined.dropFirst(2).prefix(10))
        #expect(try decoder.nextFrame() == nil)
        decoder.append(combined.dropFirst(12))

        #expect(try decoder.nextFrame() == first)
        #expect(try decoder.nextFrame() == second)
        #expect(try decoder.nextFrame() == nil)
        #expect(decoder.bufferedByteCount == 0)
    }

    @Test func rejectsZeroLengthAndOversizedFrames() {
        #expect(throws: MxrError.self) {
            _ = try MxrIPCFraming.encodeFrame(Data())
        }

        let zeroHeader = Data([0, 0, 0, 0])
        #expect(throws: MxrError.self) {
            _ = try MxrIPCFraming.decodeLengthHeader(zeroHeader)
        }

        var huge = UInt32(MxrProtocol.maxFrameBytes + 1).bigEndian
        let hugeHeader = withUnsafeBytes(of: &huge) { Data($0) }
        #expect(throws: MxrError.self) {
            _ = try MxrIPCFraming.decodeLengthHeader(hugeHeader)
        }
    }
}
