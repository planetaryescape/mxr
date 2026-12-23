import CryptoKit
import Foundation

public struct MxrAttachmentTransferMeta: Codable, Sendable, Equatable {
    public let message_id: String
    public let attachment_id: String
    public let filename: String
    public let mime_type: String
    public let length_bytes: UInt64
    public let max_chunk_bytes: UInt64
    public let sha256: String

    public init(
        message_id: String,
        attachment_id: String,
        filename: String,
        mime_type: String,
        length_bytes: UInt64,
        max_chunk_bytes: UInt64,
        sha256: String
    ) {
        self.message_id = message_id
        self.attachment_id = attachment_id
        self.filename = filename
        self.mime_type = mime_type
        self.length_bytes = length_bytes
        self.max_chunk_bytes = max_chunk_bytes
        self.sha256 = sha256
    }
}

public struct MxrAttachmentChunk: Codable, Sendable, Equatable {
    public let message_id: String
    public let attachment_id: String
    public let offset: UInt64
    public let data_base64: String

    public init(message_id: String, attachment_id: String, offset: UInt64, data_base64: String) {
        self.message_id = message_id
        self.attachment_id = attachment_id
        self.offset = offset
        self.data_base64 = data_base64
    }
}

public struct MxrDownloadedAttachment: Sendable, Equatable {
    public let messageID: String
    public let attachmentID: String
    public let filename: String
    public let mimeType: String
    public let lengthBytes: UInt64
    public let sha256: String
    public let data: Data

    public init(
        messageID: String,
        attachmentID: String,
        filename: String,
        mimeType: String,
        lengthBytes: UInt64,
        sha256: String,
        data: Data
    ) {
        self.messageID = messageID
        self.attachmentID = attachmentID
        self.filename = filename
        self.mimeType = mimeType
        self.lengthBytes = lengthBytes
        self.sha256 = sha256
        self.data = data
    }
}

public struct MxrUploadedAttachment: Codable, Sendable, Equatable {
    public let draft_id: String
    public let revision: Int64
    public let path: String
    public let filename: String
    public let size_bytes: UInt64

    public init(
        draft_id: String,
        revision: Int64,
        path: String,
        filename: String,
        size_bytes: UInt64
    ) {
        self.draft_id = draft_id
        self.revision = revision
        self.path = path
        self.filename = filename
        self.size_bytes = size_bytes
    }
}

public struct MxrDraftAttachmentChunkPlan: Sendable, Equatable {
    public let resourceID: String
    public let sha256Hex: String
    public let totalBytes: UInt64
    public let chunks: [(offset: UInt64, base64: String)]

    public init(
        resourceID: String,
        sha256Hex: String,
        totalBytes: UInt64,
        chunks: [(offset: UInt64, base64: String)]
    ) {
        self.resourceID = resourceID
        self.sha256Hex = sha256Hex
        self.totalBytes = totalBytes
        self.chunks = chunks
    }

    public static func == (lhs: MxrDraftAttachmentChunkPlan, rhs: MxrDraftAttachmentChunkPlan) -> Bool {
        lhs.resourceID == rhs.resourceID
            && lhs.sha256Hex == rhs.sha256Hex
            && lhs.totalBytes == rhs.totalBytes
            && lhs.chunks.count == rhs.chunks.count
            && zip(lhs.chunks, rhs.chunks).allSatisfy { $0.offset == $1.offset && $0.base64 == $1.base64 }
    }
}

public enum MxrAttachmentCodec {
    public static func sha256Hex(of data: Data) -> String {
        SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }

    public static func buildChunkPlan(
        data: Data,
        resourceID: String = UUID().uuidString.lowercased(),
        chunkSize: Int = MxrProtocol.defaultAttachmentChunkBytes
    ) -> MxrDraftAttachmentChunkPlan {
        let digest = sha256Hex(of: data)
        var chunks: [(offset: UInt64, base64: String)] = []
        let step = max(chunkSize, 1)
        var offset = 0
        while offset < data.count {
            let end = min(offset + step, data.count)
            let slice = data.subdata(in: offset..<end)
            chunks.append((offset: UInt64(offset), base64: slice.base64EncodedString()))
            offset = end
        }
        return MxrDraftAttachmentChunkPlan(
            resourceID: resourceID,
            sha256Hex: digest,
            totalBytes: UInt64(data.count),
            chunks: chunks
        )
    }
}
