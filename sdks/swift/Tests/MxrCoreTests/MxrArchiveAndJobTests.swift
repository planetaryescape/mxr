import Foundation
import MxrCore
import Testing

struct MxrArchiveAndJobTests {
    @Test func archiveJournalPersistsCallerIDAndRejectsIdentityConflict() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("mxr-journal-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        #expect(try MxrArchiveJournal.openExisting(dataDirectory: dir) == nil)
        let journal = try MxrArchiveJournal(dataDirectory: dir)
        #expect(try MxrArchiveJournal.openExisting(dataDirectory: dir) != nil)

        let caller1 = try journal.callerID()
        let caller2 = try journal.callerID()
        #expect(caller1 == caller2)
        #expect(UUID(uuidString: caller1) != nil)

        let workspace = MxrWorkspaceIdentity(
            workspace_id: UUID().uuidString.lowercased(),
            recovery_generation: UUID().uuidString.lowercased()
        )
        let identity = try journal.makeIdentity(workspace: workspace)
        let item = MxrArchiveItem(
            message_id: "msg-1",
            account_id: "acc-1",
            provider_id: "prov-1",
            was_inbox: true,
            state: .pending
        )
        let operation = MxrArchiveOperation(
            identity: identity,
            review_id: "rev-1",
            mutation_id: "mut-1",
            accepted: false,
            undo_available: false,
            running: false,
            started_at: 100,
            items: [item]
        )
        try journal.retain(operation)

        let loaded = try journal.load(operationID: identity.operation_id)
        #expect(loaded == operation)
        #expect(try journal.list() == [operation])

        let completedItem = MxrArchiveItem(
            message_id: "msg-1",
            account_id: "acc-1",
            provider_id: "prov-1",
            was_inbox: true,
            state: .completed
        )
        let updated = MxrArchiveOperation(
            identity: identity,
            review_id: "rev-1",
            mutation_id: "mut-1",
            accepted: true,
            undo_available: true,
            running: false,
            started_at: 100,
            items: [completedItem]
        )
        try journal.retain(updated)
        #expect(updated.isSettled)
        #expect(updated.isCompleted)

        let conflicting = MxrArchiveOperation(
            identity: identity,
            review_id: "rev-other",
            mutation_id: "mut-2",
            accepted: false,
            started_at: 200,
            items: [item]
        )
        #expect(throws: MxrError.self) {
            try journal.retain(conflicting)
        }
    }

    @Test func mutationCommandAndJobRoundTripJSON() throws {
        let encoder = MxrJSON.makeEncoder()
        let decoder = MxrJSON.makeDecoder()

        let mutation = MxrMutationCommand.archive(messageIDs: ["m1", "m2"])
        let encodedMutation = try encoder.encode(mutation)
        let jsonObject = try decoder.decode([String: MxrJSONValue].self, from: encodedMutation)
        #expect(jsonObject["mutation"] == .string("Archive"))
        #expect(try decoder.decode(MxrMutationCommand.self, from: encodedMutation) == mutation)

        let rawJob = """
        {
          "job_id": "job-42",
          "kind": "mutation",
          "status": "running",
          "progress": {
            "total": 10,
            "completed": 4,
            "succeeded": 3,
            "skipped": 1,
            "failed": 0
          },
          "started_at": 1700000000000,
          "selection": { "kind": "search", "query": "is:inbox" },
          "action": { "mutation": "Archive", "message_ids": [] }
        }
        """
        let job = try decoder.decode(MxrJob.self, from: Data(rawJob.utf8))
        #expect(job.job_id == "job-42")
        #expect(job.status == .running)
        #expect(!job.status.isTerminal)
        #expect(job.progress.completed == 4)
        #expect(job.selection == .search(query: "is:inbox", accountID: nil))
        #expect(job.action == .archive(messageIDs: []))
        #expect(job.undo_ids.isEmpty)
        #expect(job.failures.isEmpty)
    }
}
