import Foundation
import MxrCore

private struct MxrArchiveOperationEnvelope: Decodable, Sendable {
    let kind: String?
    let operation: MxrArchiveOperation
}

private struct MxrJobEnvelope: Decodable, Sendable {
    let kind: String?
    let job: MxrJob
}

private struct MxrJobsEnvelope: Decodable, Sendable {
    let kind: String?
    let jobs: [MxrJob]
}

extension MxrHTTPClient {
    public func downloadAttachmentDetails(
        messageID: String,
        attachmentID: String,
        timeout: TimeInterval? = nil
    ) async throws -> MxrDownloadedAttachment {
        struct MetaBody: Encodable, Sendable {
            let message_id: String
            let attachment_id: String
        }
        let meta: MxrAttachmentTransferMeta = try await post(
            "/api/v1/mail/attachments/transfer/metadata",
            body: MetaBody(message_id: messageID, attachment_id: attachmentID),
            timeout: timeout
        )
        guard meta.message_id == messageID,
              meta.attachment_id == attachmentID,
              meta.max_chunk_bytes > 0,
              meta.length_bytes <= UInt64(MxrProtocol.maxAttachmentBytes),
              let capacity = Int(exactly: meta.length_bytes) else {
            throw MxrError.decoding(message: "Invalid attachment details.")
        }
        var assembled = Data()
        assembled.reserveCapacity(capacity)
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
                ],
                timeout: timeout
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
        return MxrDownloadedAttachment(
            messageID: meta.message_id,
            attachmentID: meta.attachment_id,
            filename: meta.filename,
            mimeType: meta.mime_type,
            lengthBytes: meta.length_bytes,
            sha256: digest,
            data: assembled
        )
    }

    public func previewArchive(
        messageIDs: [String],
        callerID: String? = nil,
        operationID: String? = nil,
        workspace: MxrWorkspaceIdentity? = nil,
        journal: MxrArchiveJournal? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrArchiveOperation {
        if Task.isCancelled {
            throw MxrError.cancelled
        }
        let resolvedWorkspace: MxrWorkspaceIdentity
        if let workspace {
            resolvedWorkspace = workspace
        } else {
            resolvedWorkspace = try await fetchArchiveWorkspace(timeout: timeout)
        }
        let identity: MxrArchiveIdentity
        if let journal {
            if let callerID {
                let resolvedOpID = operationID ?? UUID().uuidString.lowercased()
                identity = MxrArchiveIdentity(
                    operation_id: resolvedOpID,
                    caller_id: callerID,
                    workspace: resolvedWorkspace
                )
            } else {
                identity = try journal.makeIdentity(workspace: resolvedWorkspace, operationID: operationID)
            }
        } else {
            identity = MxrArchiveIdentity(
                operation_id: operationID ?? UUID().uuidString.lowercased(),
                caller_id: callerID ?? UUID().uuidString.lowercased(),
                workspace: resolvedWorkspace
            )
        }
        struct PreviewBody: Encodable, Sendable {
            let identity: MxrArchiveIdentity
            let mutation: MxrMutationCommand
        }
        let envelope: MxrArchiveOperationEnvelope = try await post(
            "/api/v1/mail/archive-operations/preview",
            body: PreviewBody(identity: identity, mutation: .archive(messageIDs: messageIDs)),
            requireWorkspace: true,
            timeout: timeout,
            workspaceOverride: resolvedWorkspace
        )
        if let journal {
            try journal.retain(envelope.operation)
        }
        return envelope.operation
    }

    public func submitArchive(
        _ operation: MxrArchiveOperation,
        workspace: MxrWorkspaceIdentity? = nil,
        journal: MxrArchiveJournal? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrArchiveOperation {
        if Task.isCancelled {
            throw MxrError.cancelled
        }
        let sourceOperation: MxrArchiveOperation
        if let journal {
            let retained = try journal.load(operationID: operation.identity.operation_id)
            guard retained.identity == operation.identity,
                  retained.review_id == operation.review_id,
                  retained.items.map(\.message_id) == operation.items.map(\.message_id) else {
                throw MxrError.workspaceConflict(
                    message: "Archive journal entry does not match the approved review for operation \(operation.identity.operation_id)."
                )
            }
            sourceOperation = retained
        } else {
            sourceOperation = operation
        }
        let resolvedWorkspace = workspace ?? sourceOperation.identity.workspace
        struct SubmitBody: Encodable, Sendable {
            let identity: MxrArchiveIdentity
            let review_id: String
            let mutation: MxrMutationCommand
        }
        let envelope: MxrArchiveOperationEnvelope = try await post(
            "/api/v1/mail/archive-operations/submit",
            body: SubmitBody(
                identity: sourceOperation.identity,
                review_id: sourceOperation.review_id,
                mutation: .archive(messageIDs: sourceOperation.items.map(\.message_id))
            ),
            requireWorkspace: true,
            timeout: timeout,
            workspaceOverride: resolvedWorkspace
        )
        if let journal {
            try journal.retain(envelope.operation)
        }
        return envelope.operation
    }

    public func getArchiveOperation(
        identity: MxrArchiveIdentity,
        workspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrArchiveOperation {
        struct QueryBody: Encodable, Sendable {
            let identity: MxrArchiveIdentity
        }
        let resolvedWorkspace = workspace ?? identity.workspace
        let envelope: MxrArchiveOperationEnvelope = try await post(
            "/api/v1/mail/archive-operations/query",
            body: QueryBody(identity: identity),
            requireWorkspace: true,
            timeout: timeout,
            workspaceOverride: resolvedWorkspace
        )
        return envelope.operation
    }

    public func waitForArchive(
        identity: MxrArchiveIdentity,
        workspace: MxrWorkspaceIdentity? = nil,
        pollInterval: TimeInterval = 0.05,
        timeout: TimeInterval? = nil,
        onPoll: (@Sendable (MxrArchiveOperation) async -> Void)? = nil
    ) async throws -> MxrArchiveOperation {
        let interval = max(0.01, pollInterval)
        let deadline = timeout.flatMap { $0 > 0 ? Date().addingTimeInterval($0) : nil }
        let resolvedWorkspace = workspace ?? identity.workspace

        while true {
            if Task.isCancelled {
                throw MxrError.cancelled
            }
            let remaining = try remainingSeconds(until: deadline, totalTimeout: timeout)
            let operation = try await getArchiveOperation(
                identity: identity,
                workspace: resolvedWorkspace,
                timeout: remaining
            )
            if let onPoll {
                await onPoll(operation)
            }
            if !operation.running {
                _ = try remainingSeconds(until: deadline, totalTimeout: timeout)
                return operation
            }
            let waitRemaining = try remainingSeconds(until: deadline, totalTimeout: timeout)
            let sleepDuration = waitRemaining.map { min(interval, $0) } ?? interval
            do {
                try await Task.sleep(for: .seconds(sleepDuration))
            } catch is CancellationError {
                throw MxrError.cancelled
            }
        }
    }

    public func listJobs(
        workspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> [MxrJob] {
        let envelope: MxrJobsEnvelope = try await get(
            "/api/v1/mail/jobs",
            timeout: timeout,
            workspaceOverride: workspace
        )
        return envelope.jobs
    }

    public func getJob(
        id jobID: String,
        workspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrJob {
        let envelope: MxrJobEnvelope = try await get(
            segments: ["api", "v1", "mail", "jobs", jobID],
            timeout: timeout,
            workspaceOverride: workspace
        )
        return envelope.job
    }

    public func waitForJob(
        id jobID: String,
        workspace: MxrWorkspaceIdentity? = nil,
        pollInterval: TimeInterval = 0.25,
        timeout: TimeInterval? = nil,
        onPoll: (@Sendable (MxrJob) async -> Void)? = nil
    ) async throws -> MxrJob {
        let interval = max(0.01, pollInterval)
        let deadline = timeout.flatMap { $0 > 0 ? Date().addingTimeInterval($0) : nil }

        while true {
            if Task.isCancelled {
                throw MxrError.cancelled
            }
            let remaining = try remainingSeconds(until: deadline, totalTimeout: timeout)
            let job = try await getJob(id: jobID, workspace: workspace, timeout: remaining)
            if let onPoll {
                await onPoll(job)
            }
            if job.status.isTerminal {
                _ = try remainingSeconds(until: deadline, totalTimeout: timeout)
                return job
            }
            let waitRemaining = try remainingSeconds(until: deadline, totalTimeout: timeout)
            let sleepDuration = waitRemaining.map { min(interval, $0) } ?? interval
            do {
                try await Task.sleep(for: .seconds(sleepDuration))
            } catch is CancellationError {
                throw MxrError.cancelled
            }
        }
    }

    private func remainingSeconds(until deadline: Date?, totalTimeout: TimeInterval?) throws -> TimeInterval? {
        guard let deadline else { return nil }
        let remaining = deadline.timeIntervalSinceNow
        if remaining <= 0 {
            throw MxrError.timeout(seconds: totalTimeout ?? 0)
        }
        return remaining
    }
}
