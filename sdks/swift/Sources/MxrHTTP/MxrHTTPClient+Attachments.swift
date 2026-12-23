import Foundation
import MxrCore

extension MxrHTTPClient {
    public func fetchInlineImage(messageID: String, source: String) async throws -> (Data, String)? {
        guard let creds = currentCredentials() else { return nil }
        let base = try MxrURLBuilder.normalizeBaseURL(creds.serverURL)
        let url = try MxrURLBuilder.buildURL(
            base: base,
            pathSegments: ["api", "v1", "mail", "messages", messageID, "inline-image"],
            query: [URLQueryItem(name: "source", value: source)]
        )
        var headers: [String: String] = [
            "Authorization": "Bearer \(creds.accessToken)"
        ]
        let cacheKey = "\(messageID)::\(source)"
        if let etag = inlineETags[cacheKey] {
            headers["If-None-Match"] = etag
        }
        let response = try await sendDirectTransport(MxrHTTPRequest(method: .get, url: url, headers: headers))
        if response.statusCode == 304 { return nil }
        guard (200...299).contains(response.statusCode) else { return nil }
        if let etag = response.headerValue(for: "ETag") {
            if inlineETags.count >= 200, inlineETags[cacheKey] == nil {
                inlineETags.removeAll(keepingCapacity: true)
            }
            inlineETags[cacheKey] = etag
        }
        let mime = response.headerValue(for: "Content-Type") ?? "image/png"
        return (response.data, mime)
    }

    public func downloadAttachment(
        messageID: String,
        attachmentID: String
    ) async throws -> (Data, String, String) {
        struct MetaBody: Encodable {
            let message_id: String
            let attachment_id: String
        }
        let meta: MxrAttachmentTransferMeta = try await post(
            "/api/v1/mail/attachments/transfer/metadata",
            body: MetaBody(message_id: messageID, attachment_id: attachmentID)
        )
        guard meta.message_id == messageID,
              meta.attachment_id == attachmentID,
              meta.max_chunk_bytes > 0 else {
            throw MxrError.decoding(message: "Invalid attachment details.")
        }
        var assembled = Data()
        var offset: UInt64 = 0
        while offset < meta.length_bytes {
            if Task.isCancelled {
                throw MxrError.cancelled
            }
            let chunkLen = min(meta.max_chunk_bytes, meta.length_bytes - offset)
            let chunk: MxrAttachmentChunk = try await get(
                "/api/v1/mail/attachments/transfer/chunk",
                query: [
                    URLQueryItem(name: "message_id", value: messageID),
                    URLQueryItem(name: "attachment_id", value: attachmentID),
                    URLQueryItem(name: "offset", value: String(offset)),
                    URLQueryItem(name: "length", value: String(chunkLen))
                ]
            )
            guard chunk.message_id == messageID,
                  chunk.attachment_id == attachmentID,
                  chunk.offset == offset,
                  let bytes = Data(base64Encoded: chunk.data_base64),
                  UInt64(bytes.count) == chunkLen else {
                throw MxrError.decoding(message: "Incomplete attachment. Try the download again.")
            }
            assembled.append(bytes)
            offset += chunkLen
        }
        let digest = MxrAttachmentCodec.sha256Hex(of: assembled)
        guard digest == meta.sha256 else {
            throw MxrError.decoding(message: "The downloaded file differs from the original. Try again.")
        }
        return (assembled, meta.filename, meta.mime_type)
    }

    public func uploadComposeAttachment(
        draftPath: String,
        accountID: String,
        draftID: String,
        filename: String,
        mimeType: String,
        data: Data
    ) async throws -> MxrUploadedAttachment {
        guard data.count <= MxrProtocol.maxAttachmentBytes else {
            throw MxrError.server(
                status: 413,
                code: "attachment_too_large",
                message: "Attachments must be 25 MB or smaller."
            )
        }
        let plan = MxrAttachmentCodec.buildChunkPlan(data: data)
        struct AttachmentMeta: Encodable {
            let id: String
            let draft_id: String
            let account_id: String
            let filename: String
            let mime_type: String
            let length_bytes: UInt64
            let sha256: String
        }
        struct BeginBody: Encodable {
            let draft_path: String
            let account_id: String
            let operation: String
            let metadata: AttachmentMeta
        }
        struct BeginResp: Decodable {
            let draft_id: String
            let revision: Int64
        }
        let declared: BeginResp = try await post(
            "/api/v1/mail/compose/session/attachment",
            body: BeginBody(
                draft_path: draftPath,
                account_id: accountID,
                operation: "begin",
                metadata: AttachmentMeta(
                    id: plan.resourceID,
                    draft_id: draftID,
                    account_id: accountID,
                    filename: filename,
                    mime_type: mimeType.isEmpty ? "application/octet-stream" : mimeType,
                    length_bytes: plan.totalBytes,
                    sha256: plan.sha256Hex
                )
            ),
            requireWorkspace: true
        )

        struct ChunkBody: Encodable {
            let draft_path: String
            let account_id: String
            let operation: String
            let resource_id: String
            let offset: UInt64
            let content_base64: String
        }
        struct ChunkResp: Decodable { let ok: Bool }
        for chunk in plan.chunks {
            if Task.isCancelled {
                throw MxrError.cancelled
            }
            let _: ChunkResp = try await post(
                "/api/v1/mail/compose/session/attachment",
                body: ChunkBody(
                    draft_path: draftPath,
                    account_id: accountID,
                    operation: "chunk",
                    resource_id: plan.resourceID,
                    offset: chunk.offset,
                    content_base64: chunk.base64
                ),
                requireWorkspace: true
            )
        }

        struct FinalizeBody: Encodable {
            let draft_path: String
            let account_id: String
            let operation: String
            let resource_id: String
            let expected_revision: Int64
        }
        return try await post(
            "/api/v1/mail/compose/session/attachment",
            body: FinalizeBody(
                draft_path: draftPath,
                account_id: accountID,
                operation: "finalize",
                resource_id: plan.resourceID,
                expected_revision: declared.revision
            ),
            requireWorkspace: true
        )
    }
}
