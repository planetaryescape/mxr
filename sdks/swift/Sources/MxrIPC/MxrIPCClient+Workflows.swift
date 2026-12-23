import Foundation
import MxrCore

extension MxrIPCClient {
    public func count(
        query: String,
        accountID: String? = nil,
        mode: String? = nil,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil,
        allowRetry: Bool? = nil
    ) async throws -> UInt32 {
        let data = try await call(
            .count(query: query, accountID: accountID, mode: mode),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout,
            allowRetry: allowRetry
        )
        guard case .count(let total) = data else {
            throw MxrError.decoding(message: "Unexpected response to Count.")
        }
        return total
    }

    public func createLabel(
        name: String,
        color: String? = nil,
        accountID: String? = nil,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrIPCLabel {
        let data = try await call(
            .createLabel(name: name, color: color, accountID: accountID),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout,
            allowRetry: false
        )
        guard case .label(let label) = data else {
            throw MxrError.decoding(message: "Unexpected response to CreateLabel.")
        }
        return label
    }

    public func listThreads(
        accountID: String? = nil,
        labelID: String? = nil,
        limit: UInt32 = 50,
        offset: UInt32 = 0,
        sort: String? = nil,
        labelRole: String? = nil,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> [MxrIPCThread] {
        let data = try await call(
            .listThreads(
                accountID: accountID,
                labelID: labelID,
                limit: limit,
                offset: offset,
                sort: sort,
                labelRole: labelRole
            ),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .threads(let threads) = data else {
            throw MxrError.decoding(message: "Unexpected response to ListThreads.")
        }
        return threads
    }

    public func getThread(
        threadID: String,
        limit: UInt32? = nil,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrIPCThreadDetail {
        let data = try await call(
            .getThread(threadID: threadID, limit: limit),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .thread(let detail) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetThread.")
        }
        return detail
    }

    public func getBody(
        messageID: String,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrIPCMessageBody {
        let data = try await call(
            .getBody(messageID: messageID),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .body(let body) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetBody.")
        }
        return body
    }

    public func downloadAttachment(
        messageID: String,
        attachmentID: String,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrDownloadedAttachment {
        let metaData = try await call(
            .getAttachmentTransferMetadata(messageID: messageID, attachmentID: attachmentID),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .attachmentTransferMetadata(let meta) = metaData,
              meta.message_id == messageID,
              meta.attachment_id == attachmentID,
              meta.max_chunk_bytes > 0,
              meta.length_bytes <= UInt64(MxrProtocol.maxAttachmentBytes),
              let capacity = Int(exactly: meta.length_bytes) else {
            throw MxrError.decoding(message: "Invalid attachment transfer metadata.")
        }

        var assembled = Data()
        assembled.reserveCapacity(capacity)
        var offset: UInt64 = 0
        while offset < meta.length_bytes {
            if Task.isCancelled {
                throw MxrError.cancelled
            }
            let chunkLen = min(meta.max_chunk_bytes, meta.length_bytes - offset)
            guard let chunkLenU32 = UInt32(exactly: chunkLen) else {
                throw MxrError.decoding(message: "Attachment chunk length exceeds supported range.")
            }
            let chunkData = try await call(
                .readAttachmentChunk(
                    messageID: messageID,
                    attachmentID: attachmentID,
                    offset: offset,
                    length: chunkLenU32
                ),
                expectedWorkspace: expectedWorkspace,
                timeout: timeout
            )
            guard case .attachmentChunk(let chunk) = chunkData,
                  chunk.message_id == messageID,
                  chunk.attachment_id == attachmentID,
                  chunk.offset == offset,
                  let bytes = Data(base64Encoded: chunk.data_base64),
                  UInt64(bytes.count) == chunkLen else {
                throw MxrError.decoding(message: "Incomplete attachment chunk.")
            }
            assembled.append(bytes)
            offset += chunkLen
        }

        let digest = MxrAttachmentCodec.sha256Hex(of: assembled)
        guard digest == meta.sha256 else {
            throw MxrError.decoding(message: "Attachment SHA-256 verification failed.")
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
            resolvedWorkspace = try await archiveWorkspace(timeout: timeout)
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

        let data = try await call(
            .previewArchive(identity: identity, mutation: .archive(messageIDs: messageIDs)),
            expectedWorkspace: resolvedWorkspace,
            timeout: timeout
        )
        guard case .archiveOperation(let operation) = data else {
            throw MxrError.decoding(message: "Unexpected response to PreviewArchive.")
        }
        if let journal {
            try journal.retain(operation)
        }
        return operation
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
        let data = try await call(
            .submitArchive(
                identity: sourceOperation.identity,
                reviewID: sourceOperation.review_id,
                mutation: .archive(messageIDs: sourceOperation.items.map(\.message_id))
            ),
            expectedWorkspace: resolvedWorkspace,
            timeout: timeout,
            allowRetry: false
        )
        guard case .archiveOperation(let submitted) = data else {
            throw MxrError.decoding(message: "Unexpected response to SubmitArchive.")
        }
        if let journal {
            try journal.retain(submitted)
        }
        return submitted
    }

    public func getArchiveOperation(
        identity: MxrArchiveIdentity,
        workspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrArchiveOperation {
        let resolvedWorkspace = workspace ?? identity.workspace
        let data = try await call(
            .getArchiveOperation(identity: identity),
            expectedWorkspace: resolvedWorkspace,
            timeout: timeout
        )
        guard case .archiveOperation(let operation) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetArchiveOperation.")
        }
        return operation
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
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> [MxrJob] {
        let data = try await call(
            .listJobs,
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .jobs(let jobs) = data else {
            throw MxrError.decoding(message: "Unexpected response to ListJobs.")
        }
        return jobs
    }

    public func getJob(
        id jobID: String,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
        timeout: TimeInterval? = nil
    ) async throws -> MxrJob {
        let data = try await call(
            .getJob(jobID: jobID),
            expectedWorkspace: expectedWorkspace,
            timeout: timeout
        )
        guard case .job(let job) = data else {
            throw MxrError.decoding(message: "Unexpected response to GetJob.")
        }
        return job
    }

    public func waitForJob(
        id jobID: String,
        expectedWorkspace: MxrWorkspaceIdentity? = nil,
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
            let job = try await getJob(id: jobID, expectedWorkspace: expectedWorkspace, timeout: remaining)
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
