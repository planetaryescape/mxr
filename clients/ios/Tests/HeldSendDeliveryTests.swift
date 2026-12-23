import Foundation
import os
import Security
import Testing
@testable import Mxr

@MainActor
struct HeldSendDeliveryTests {
    private static func makeStore(host: String, undoSeconds: Int) -> (AppStore, URL) {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let creds = MxrCredentials(
            serverURL: "https://\(host)",
            accessToken: "test-token",
            deviceName: "Test",
            workspaceID: "ws-1",
            recoveryGeneration: "1",
            isSampleMode: false
        )
        let api = MxrAPIClient(credentials: creds, protocolClasses: [StubURLProtocol.self])
        let cache = MxrCacheStore(directory: dir)
        let store = AppStore(api: api, cache: cache, loadSavedCredentials: false)
        store.credentials = creds
        store.undoSendSeconds = undoSeconds
        store.messagesData = sampleMessages(threadID: "thr-1", personEmail: "pat@example.com")
        return (store, dir)
    }

    @Test func inlineReplyRestoresOnlyInItsConversationAndKeepsTheLastEdit() async throws {
        let (store, dir) = Self.makeStore(host: "reply-cache.example", undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        store.enterSampleMode()
        let pat = ComposeTrigger(kind: "reply", messageID: "msg-pat-2", threadID: "thr-pat-rustconf")
        let wendy = ComposeTrigger(kind: "reply", messageID: "msg-wendy-1", threadID: "thr-wendy-api")
        let reply = MailReplyDraft()
        reply.update("Thu", for: pat, store: store)
        reply.update("Thursday works.", for: pat, store: store)
        await reply.save()

        let other = MailReplyDraft()
        await other.restore(wendy, store: store)
        #expect(other.text.isEmpty)
        #expect(other.model == nil)

        let resumed = MailReplyDraft()
        await resumed.restore(pat, store: store)
        #expect(resumed.text == "Thursday works.")
        let model = try #require(resumed.model)
        #expect(model.to == ["pat@studio.example"])
        await model.discard()
        let afterDiscard = MailReplyDraft()
        await afterDiscard.restore(pat, store: store)
        #expect(afterDiscard.text.isEmpty)
    }

    @Test func adoptingAWorkspaceKeepsComposersBoundToTheCurrentSession() throws {
        let (store, dir) = Self.makeStore(host: "workspace-adopt.example", undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let current = try #require(store.credentials)
        let moved = current.updatingWorkspace(id: "ws-2", generation: "2")
        store.adoptClientCredentials(moved)
        #expect(store.credentials == moved)
        #expect(DraftProfile(store: store)?.namespace == moved.cacheNamespace)

        let otherSession = MxrCredentials(
            serverURL: current.serverURL,
            accessToken: "other-token",
            deviceName: "Test",
            workspaceID: "ws-3",
            recoveryGeneration: "3",
            isSampleMode: false
        )
        store.adoptClientCredentials(otherSession)
        #expect(store.credentials == moved)
        store.keychain.delete()
    }

    @Test func aFailedCredentialSaveIsRetriedOnTheNextSync() async throws {
        let (store, dir) = Self.makeStore(host: "credential-retry.example", undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let current = try #require(store.credentials)
        let moved = current.updatingWorkspace(id: "ws-2", generation: "2")
        var saved: [MxrCredentials] = []
        store.saveCredentialsToKeychain = { _ in throw KeychainError.unexpectedStatus(errSecInteractionNotAllowed) }
        await store.api.updateCredentials(moved)
        store.syncClientCredentials()
        #expect(store.credentials == moved)
        #expect(store.credentialsAwaitingSave)

        store.saveCredentialsToKeychain = { saved.append($0) }
        await store.refreshAll()
        #expect(saved == [moved])
        #expect(!store.credentialsAwaitingSave)
        store.syncClientCredentials()
        #expect(saved == [moved])
    }

    @Test func aCredentialCheckThatFinishesAfterSignOutIsDiscarded() async throws {
        let host = "verify-signout.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let creds = try #require(store.credentials)
        var saved: [MxrCredentials] = []
        store.saveCredentialsToKeychain = { saved.append($0) }
        StubURLProtocol.handle(host: host) { request, _ in
            guard request.url?.path == "/api/v1/remote/ready" else { return .init(status: 500, body: "{}") }
            Thread.sleep(forTimeInterval: 0.5)
            return .init(status: 200, body: #"{"workspace":{"workspace_id":"ws-9","recovery_generation":"9"}}"#)
        }
        let launch = Task { await store.bootstrapAuthenticated(creds, verifyFirst: true) }
        try await Task.sleep(for: .milliseconds(100))
        await store.signOut()
        await launch.value
        #expect(store.credentials == nil)
        #expect(saved.isEmpty)
        #expect(store.api.currentCredentials() == nil)
    }

    @Test func savingCredentialsAgainReplacesTheSavedRecord() throws {
        let keychain = KeychainStore(service: "xyz.planetaryescape.Mxr.tests", account: UUID().uuidString)
        defer { keychain.delete() }
        let first = MxrCredentials(
            serverURL: "https://keychain.example",
            accessToken: "test-token",
            deviceName: "Test",
            workspaceID: "ws-1",
            recoveryGeneration: "1",
            isSampleMode: false
        )
        let second = first.updatingWorkspace(id: "ws-2", generation: "2")
        try keychain.save(first)
        try keychain.save(second)
        #expect(keychain.load() == second)
    }

    @Test func aComposerOpenedBeforeTheStoreCatchesUpBindsToTheAdoptedWorkspace() async throws {
        let host = "workspace-race.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        StubURLProtocol.stub(host: host, .init(status: 200, body: #"{"session":{"draftId":"d1","draftPath":"d1.md","revision":1}}"#))
        let current = try #require(store.credentials)
        let moved = current.updatingWorkspace(id: "ws-2", generation: "2")
        await store.api.updateCredentials(moved)
        #expect(store.credentials == current)
        let model = ComposeModel()
        await model.start(trigger: ComposeTrigger(kind: "new"), store: store)
        #expect(store.credentials == moved)
        #expect(model.profile?.namespace == moved.cacheNamespace)
        #expect(model.profile?.store === store)
        let opened = try #require(StubURLProtocol.seen(host: host).first)
        #expect(opened.value(forHTTPHeaderField: "x-mxr-workspace") == moved.workspaceHeaderJSON)
        store.keychain.delete()
    }

    @Test func typingWhileASavedReplyRestoresKeepsTheSavedReply() async throws {
        let (store, dir) = Self.makeStore(host: "reply-restore.example", undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        store.enterSampleMode()
        let pat = ComposeTrigger(kind: "reply", messageID: "msg-pat-2", threadID: "thr-pat-rustconf")
        let saved = MailReplyDraft()
        saved.update("Thursday works.", for: pat, store: store)
        await saved.save()

        let resumed = MailReplyDraft()
        let restoring = Task { await resumed.restore(pat, store: store) }
        var sawRestoring = false
        for _ in 0..<500 where !sawRestoring {
            sawRestoring = resumed.isRestoring
            if !sawRestoring { await Task.yield() }
        }
        #expect(sawRestoring)
        resumed.update("New text", for: pat, store: store)
        await restoring.value
        #expect(!resumed.isRestoring)
        #expect(resumed.text == "Thursday works.")
        #expect(resumed.model?.body == "Thursday works.")
        await resumed.model?.discard()
    }

    @Test func typingBeforeRestorationKeepsTheSavedReplyAndTheNewParagraph() async throws {
        let host = "typing-before-restore.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "draft-1", namespace: namespace, accountID: "acc-1", threadID: "thr-1",
            to: ["pat@example.com"], bodyMarkdown: "I booked the train.", serverDraftPath: "plan.md", serverRevision: 2
        ))
        StubURLProtocol.handle(host: host) { request, _ in
            if request.url?.lastPathComponent == "restore" {
                return .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"plan.md","revision":2,"frontmatter":{"attach":["ticket.pdf"]}}}"#)
            }
            return .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"plan.md","revision":3}}"#)
        }
        let trigger = ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1")
        let reply = MailReplyDraft()
        reply.update("Meet me", for: trigger, store: store)
        reply.update("Meet me at noon.", for: trigger, store: store)
        await reply.save()
        let expected = "I booked the train.\n\nMeet me at noon."
        #expect(reply.text == expected)
        #expect(reply.model?.body == expected)
        let restored = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: namespace)
        #expect(restored?.bodyMarkdown == expected)
        #expect(restored?.attachmentPaths == ["ticket.pdf"])
        let sent = try #require(StubURLProtocol.sentBodies(host: host).last)
        let payload = try #require(JSONSerialization.jsonObject(with: sent) as? [String: Any])
        #expect(payload["body"] as? String == expected)
    }

    @Test func expandingWithAnUnavailableCacheKeepsTheLiveReplyUntilDiscard() async throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try Data().write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        let store = AppStore(cache: MxrCacheStore(directory: file), loadSavedCredentials: false)
        store.enterSampleMode()
        let trigger = ComposeTrigger(kind: "reply", messageID: "msg-pat-2", threadID: "thr-pat-rustconf")
        let draft = MailReplyDraft()
        draft.update("Thursday works.", for: trigger, store: store)
        await draft.save()
        let handoff = await draft.expand(trigger, store: store)
        let expanded = try #require(handoff)
        let model = try #require(expanded.inlineReply?.model)
        #expect(model === draft.model)
        #expect(model.localSaveFailed)
        #expect(model.saveError != nil)
        #expect(model.body == "Thursday works.")
        await model.start(trigger: expanded, store: store)
        model.body = "Thursday afternoon works."
        model.cc = ["guest@example.com"]
        expanded.inlineReply?.returnFromComposer(model)
        #expect(draft.text == "Thursday afternoon works.")
        #expect(draft.model?.cc == ["guest@example.com"])
        await model.discard()
        expanded.inlineReply?.returnFromComposer(nil)
        #expect(draft.text.isEmpty)
        #expect(draft.model == nil)
    }

    @Test func typingInlineDoesNotAppendOrReplaceAReplyFromAnotherDevice() async throws {
        let host = "reply-other-device.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        StubURLProtocol.handle(host: host) { request, _ in
            if request.url?.lastPathComponent == "session" {
                return .init(status: 200, body: #"{"session":{"draftId":"other","draftPath":"other.md","revision":2,"bodyMarkdown":"Desktop text"}}"#)
            }
            return .init(status: 404, body: "{}")
        }
        let trigger = ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1")
        let reply = MailReplyDraft()
        reply.update("Phone text", for: trigger, store: store)
        await reply.save()
        let model = try #require(reply.model)
        #expect(model.body == "Phone text")
        #expect(model.draftPath == nil)
        #expect(model.saveError?.contains("Drafts") == true)
        #expect(!StubURLProtocol.seen(host: host).contains { $0.url?.lastPathComponent == "update" })
    }

    @Test func replyKeepsUploadedFilesWhenReopenedAndSavesAnExplicitRemoval() async throws {
        let host = "draft-with-file.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        let trigger = ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1")
        let legacy = LocalDraftRecord(
            id: "draft-1", namespace: namespace, accountID: "acc-1", threadID: "thr-1",
            bodyMarkdown: "Edited locally", serverDraftPath: "old.md", serverRevision: 2
        )
        await store.cache.saveLocalDraft(legacy)
        StubURLProtocol.handle(host: host) { request, _ in
            if request.url?.path.hasSuffix("/restore") == true {
                return .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"draft.md","revision":2,"bodyMarkdown":"Older","frontmatter":{"attach":["files/trains.pdf"]}}}"#)
            }
            return .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"draft.md","revision":3}}"#)
        }
        let reply = MailReplyDraft()
        await reply.restore(trigger, store: store)
        #expect(reply.text == "Edited locally")
        #expect(reply.model?.attachments.first?.name == "trains.pdf")
        await reply.save()
        #expect(StubURLProtocol.seen(host: host).count == 1)
        reply.update("Thursday works.", for: trigger, store: store)
        await reply.save()
        let request = try #require(StubURLProtocol.sentBodies(host: host).last)
        let payload = try #require(JSONSerialization.jsonObject(with: request) as? [String: Any])
        #expect(payload["attach"] as? [String] == ["files/trains.pdf"])
        #expect(payload["draft_path"] as? String == "draft.md")
        #expect(payload["body"] as? String == "Thursday works.")

        let expanded = ComposeModel()
        await expanded.start(trigger: trigger, store: store)
        #expect(StubURLProtocol.seen(host: host).count == 2)
        let file = try #require(expanded.attachments.first)
        #expect(file.data == nil)
        expanded.removeAttachment(file.id)
        await expanded.saveNow()
        let cached = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: namespace)
        #expect(cached?.attachmentPaths == [])
    }

    @Test func missingAttachmentListKeepsEditsLocalUntilTheDraftCanBeChecked() async throws {
        let host = "offline-legacy-draft.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        StubURLProtocol.stub(host: host, .init(status: 503, body: #"{"error":"Unavailable"}"#))
        let namespace = try #require(store.credentials?.cacheNamespace)
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "draft-1", namespace: namespace, accountID: "acc-1", threadID: "thr-1",
            serverDraftPath: "draft-1.md", serverRevision: 2
        ))
        let model = ComposeModel()
        await model.start(trigger: ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1"), store: store)
        model.body = "Updated"
        await #expect(throws: ComposeError.self) { try await model.safetyCheck() }
        #expect(StubURLProtocol.seen(host: host).compactMap { $0.url?.path } == Array(repeating: "/api/v1/mail/compose/session/restore", count: 2))
        let saved = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: namespace)
        #expect(saved?.bodyMarkdown == "Updated")
        #expect(saved?.attachmentPaths == nil)

        StubURLProtocol.handle(host: host) { request, _ in
            switch request.url?.lastPathComponent {
            case "restore":
                .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"online.md","revision":2,"bodyMarkdown":"Before","frontmatter":{"attach":["files/plan.pdf"]}}}"#)
            case "update":
                .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"online.md","revision":3}}"#)
            case "safety-check":
                .init(status: 200, body: #"{"report":{"blocked":false}}"#)
            default:
                .init(status: 404, body: "{}")
            }
        }
        _ = try await model.safetyCheck()
        #expect(model.body == "Updated")
        #expect(model.uploadedAttachmentPaths == ["files/plan.pdf"])
        #expect(model.draftPath == "online.md")
        #expect(model.saveError == nil)
    }

    @Test func discardingAnOlderPhoneReplyLeavesTheNewerServerDraftAlone() async throws {
        let host = "changed-legacy-draft.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "draft-1", namespace: namespace, accountID: "acc-1", threadID: "thr-1",
            bodyMarkdown: "First draft", serverDraftPath: "draft-1.md", serverRevision: 2
        ))
        StubURLProtocol.stub(host: host, .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"draft-1.md","revision":3,"bodyMarkdown":"Desktop text","frontmatter":{"attach":["files/new.pdf"]}}}"#))
        let model = ComposeModel()
        await model.start(trigger: ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1"), store: store)
        #expect(model.body == "First draft")
        model.body = "Phone text"
        await #expect(throws: ComposeError.self) { try await model.safetyCheck() }
        #expect(model.saveError?.contains("server draft changed") == true)
        let saved = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: namespace)
        #expect(saved?.bodyMarkdown == "Phone text")
        #expect(saved?.attachmentPaths == nil)
        #expect(saved?.serverRevision == 2)
        await model.discard()
        let remaining = await store.cache.listLocalDrafts(namespace: namespace)
        #expect(remaining.isEmpty)
        #expect(StubURLProtocol.seen(host: host).compactMap { $0.url?.lastPathComponent } == ["restore", "restore"])
    }

    @Test func switchingMailboxesBeforePreparationDoesNotSaveOrSendTheReply() async throws {
        let host = "switch-reply.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let original = try #require(store.credentials)
        let other = original.updatingWorkspace(id: "other", generation: "2")
        let draft = MailReplyDraft()
        draft.update("For Pat", for: ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1"), store: store)
        store.credentials = other
        await store.api.updateCredentials(other)
        await draft.save()
        let model = try #require(draft.model)
        await #expect(throws: ComposeError.self) { try await model.deliver(overrideToken: nil, sendAt: nil, doneHere: false) }
        let oldRecords = await store.cache.listLocalDrafts(namespace: original.cacheNamespace)
        let newRecords = await store.cache.listLocalDrafts(namespace: other.cacheNamespace)
        #expect(oldRecords.isEmpty)
        #expect(newRecords.isEmpty)
        #expect(StubURLProtocol.seen(host: host).isEmpty)
    }

    @Test func aPrefilledMessageCannotFollowAWorkspaceChange() async throws {
        let host = "prefilled-workspace.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer {
            store.keychain.delete()
            try? FileManager.default.removeItem(at: dir)
        }
        let original = try #require(store.credentials)
        let other = original.updatingWorkspace(id: "other", generation: "2")
        let profile = try #require(DraftProfile(store: store))
        let model = ComposeModel(profile: profile)
        await store.api.updateCredentials(other)
        await model.start(trigger: ComposeTrigger(initialTo: "pat@example.com", initialBody: "For Pat"), store: store)
        await model.saveNow()
        #expect(model.profile?.store == nil)
        #expect(model.saveError != nil)
        let records = await store.cache.listLocalDrafts(namespace: other.cacheNamespace)
        #expect(records.isEmpty)
        #expect(StubURLProtocol.seen(host: host).isEmpty)
    }

    @Test func aPreparedSendCannotFollowAWorkspaceChange() async throws {
        let host = "prepared-send.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer {
            store.keychain.delete()
            try? FileManager.default.removeItem(at: dir)
        }
        let original = try #require(store.credentials)
        let request = HeldSendDelivery.Request(
            draftPath: "draft.md", draftID: "draft-1", accountID: "acc-1", expectedRevision: 1,
            threadID: "thr-1", replyToMessageID: "msg-1", reopenKind: "reply",
            label: "Pat", sendingMessage: "Sending to Pat", sentMessage: "Sent to Pat"
        )
        await store.api.updateCredentials(original.updatingWorkspace(id: "other", generation: "2"))
        await #expect(throws: ComposeError.self) {
            try await HeldSendDelivery.deliver(request, store: store)
        }
        #expect(StubURLProtocol.seen(host: host).isEmpty)
    }

    @Test func aNewReplyUsesTheGatewaysWorkspaceBeforeTheNextMailboxRefresh() async throws {
        let host = "adopted-workspace.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer {
            store.keychain.delete()
            try? FileManager.default.removeItem(at: dir)
        }
        let registered = try #require(store.credentials)
        let active = registered.updatingWorkspace(id: "ws-1", generation: "2")
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "old", namespace: registered.cacheNamespace, accountID: "acc-1", threadID: "thr-1", bodyMarkdown: "Previous"
        ))
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "current", namespace: active.cacheNamespace, accountID: "acc-1", threadID: "thr-1",
            bodyMarkdown: "Current", attachmentPaths: [], serverDraftPath: "current.md", serverRevision: 1
        ))
        await store.api.updateCredentials(active)
        StubURLProtocol.stub(host: host, .init(status: 200, body: #"{"session":{"draftId":"current","draftPath":"current.md","revision":2}}"#))
        let trigger = ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1")
        let reply = MailReplyDraft()
        await reply.restore(trigger, store: store)
        #expect(reply.text == "Current")
        #expect(store.credentials == active)
        reply.update("Edited", for: trigger, store: store)
        await reply.save()
        let current = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: active.cacheNamespace)
        let previous = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: registered.cacheNamespace)
        #expect(current?.bodyMarkdown == "Edited")
        #expect(previous?.bodyMarkdown == "Previous")
        let update = try #require(StubURLProtocol.seen(host: host).last)
        #expect(update.value(forHTTPHeaderField: "x-mxr-workspace") == active.workspaceHeaderJSON)
    }

    @Test func aReplyCannotReopenAfterTheConnectedUserChanges() async throws {
        let host = "stale-composer.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let registered = try #require(store.credentials)
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "draft-1", namespace: registered.cacheNamespace, accountID: "acc-1", threadID: "thr-1", bodyMarkdown: "First"
        ))
        let trigger = ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1")
        let reply = MailReplyDraft()
        await reply.restore(trigger, store: store)
        let before = await reply.expand(trigger, store: store)
        #expect(before != nil)
        store.credentials = nil
        let signedOut = await reply.expand(trigger, store: store)
        #expect(signedOut == nil)
        let replacement = MxrCredentials(
            serverURL: registered.serverURL, accessToken: "second-token", deviceName: "Test",
            workspaceID: registered.workspaceID, recoveryGeneration: registered.recoveryGeneration
        )
        await store.api.updateCredentials(replacement)
        store.credentials = replacement
        let after = await reply.expand(trigger, store: store)
        #expect(after == nil)
        #expect(StubURLProtocol.seen(host: host).isEmpty)
    }

    @Test func aChangedGatewayBlocksTheBoundClientBeforeAnyUpload() async throws {
        let host = "changed-gateway.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let profile = try #require(DraftProfile(store: store))
        let original = try #require(store.credentials)
        await store.api.updateCredentials(original.updatingWorkspace(id: "other", generation: "1"))
        await #expect(throws: MxrAPIError.self) {
            try await profile.api.uploadComposeAttachment(
                draftPath: "draft.md", accountID: "acc-1", draftID: "draft-1",
                filename: "plan.txt", mimeType: "text/plain", data: Data("private".utf8)
            )
        }
        #expect(StubURLProtocol.seen(host: host).isEmpty)
    }

    @Test func aFilePickedDuringStartupSurvivesSessionRestoration() async throws {
        let host = "early-file.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        StubURLProtocol.handle(host: host) { request, data in
            let body = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
            switch body?["operation"] as? String {
            case "begin":
                return .init(status: 200, body: #"{"draft_id":"draft-1","revision":1}"#)
            case "chunk":
                return .init(status: 200, body: #"{"ok":true}"#)
            case "finalize":
                return .init(status: 200, body: #"{"draft_id":"draft-1","revision":2,"path":"files/plan.txt","filename":"plan.txt","size_bytes":5}"#)
            default:
                return .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"draft.md","revision":1,"frontmatter":{"attach":[]}}}"#)
            }
        }
        let model = ComposeModel()
        let problem = model.addAttachment(name: "plan.txt", mimeType: "text/plain", data: Data("hello".utf8))
        #expect(problem == nil)
        await model.start(trigger: ComposeTrigger(), store: store)
        await model.saveNow()
        #expect(model.uploadedAttachmentPaths == ["files/plan.txt"])
        #expect(model.attachments.first?.data == nil)
        #expect(StubURLProtocol.seen(host: host).filter { $0.url?.lastPathComponent == "attachment" }.count == 3)
    }

    @Test func aFailedReplacementRetainsTheLocalKeyUntilAnotherSaveSucceeds() async throws {
        let host = "retry-draft.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "phone", namespace: namespace, accountID: "acc-1", threadID: "thr-1", bodyMarkdown: "Phone"
        ))
        await store.cache.saveLocalDraft(LocalDraftRecord(id: "online", namespace: "other", accountID: "acc-2", bodyMarkdown: "Other"))
        StubURLProtocol.stub(host: host, .init(status: 200, body: #"{"session":{"draftId":"online","draftPath":"draft.md","revision":1}}"#))
        let model = ComposeModel()
        await model.start(trigger: ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1"), store: store)
        await model.saveNow(requireServer: true)
        #expect(model.localSaveFailed)
        #expect(model.localDraftID == "phone")
        let untouched = await store.cache.listLocalDrafts(namespace: "other")
        #expect(untouched.map(\.bodyMarkdown) == ["Other"])
        StubURLProtocol.handle(host: host) { request, _ in
            request.url?.lastPathComponent == "safety-check"
                ? .init(status: 200, body: #"{"report":{"blocked":false}}"#)
                : .init(status: 200, body: #"{"session":{"draftId":"online","draftPath":"draft.md","revision":1}}"#)
        }
        _ = try await model.safetyCheck()
        #expect(model.localSaveFailed)
        #expect(model.saveError != nil)
        await store.cache.clearNamespace("other")
        await model.saveNow()
        #expect(!model.localSaveFailed)
        #expect(model.localDraftID == "online")
        let records = await store.cache.listLocalDrafts(namespace: namespace)
        #expect(records.map(\.id) == ["online"])
        await model.discard()
        let after = await store.cache.listLocalDrafts(namespace: namespace)
        #expect(after.isEmpty)
    }

    @Test func switchingReplyActionsCallsOutTheCurrentRecipientsWithoutChangingThem() {
        let model = ComposeModel()
        model.kind = "reply_all"
        model.to = ["pat@example.com"]
        model.cc = ["alex@example.com"]
        model.bcc = ["copy@example.com"]
        #expect(model.replyRecipientSummary == "To pat@example.com\nCc alex@example.com\nBcc copy@example.com")
        #expect(model.replyAudienceChange(for: "reply_all") == nil)
        let message = model.replyAudienceChange(for: "reply")
        #expect(message?.contains("Cc alex@example.com") == true)
        #expect(message?.contains("Bcc copy@example.com") == true)
        model.kind = "reply"
        #expect(model.replyAudienceChange(for: "reply_all")?.contains("To pat@example.com") == true)
        #expect(model.allRecipients == ["pat@example.com", "alex@example.com", "copy@example.com"])
    }

    @Test func sendingAnOfflineReplyStartsOneSessionAndChecksTheEditedDraft() async throws {
        let host = "resumed-offline.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "local", namespace: namespace, accountID: "acc-1", threadID: "thr-1",
            replyToMessageID: "msg-1", to: ["pat@example.com"], subject: "Plan", bodyMarkdown: "Old"
        ))
        let trigger = ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1")
        let reply = MailReplyDraft()
        await reply.restore(trigger, store: store)
        reply.update("I can make it.", for: trigger, store: store)
        await reply.save()
        #expect(StubURLProtocol.seen(host: host).isEmpty)
        let model = try #require(reply.model)
        StubURLProtocol.stub(host: host, .init(status: 503, body: "{}"))
        await #expect(throws: ComposeError.self) { try await model.safetyCheck() }
        let offline = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: namespace)
        #expect(offline?.bodyMarkdown == "I can make it.")
        #expect(offline?.id == "local")

        StubURLProtocol.handle(host: host) { request, _ in
            switch request.url?.lastPathComponent {
            case "session":
                .init(status: 200, body: #"{"session":{"draftId":"server","draftPath":"server.md","revision":1,"accountId":"acc-1","frontmatter":{"to":["pat@example.com"]}}}"#)
            case "update":
                .init(status: 200, body: #"{"session":{"draftId":"server","draftPath":"server.md","revision":2}}"#)
            case "safety-check":
                .init(status: 200, body: #"{"report":{"blocked":false}}"#)
            default:
                .init(status: 404, body: "{}")
            }
        }
        _ = try await model.safetyCheck()
        let requests = StubURLProtocol.seen(host: host).compactMap { $0.url?.lastPathComponent }
        try #require(requests == ["session", "session", "update", "safety-check"])
        let bodies = StubURLProtocol.sentBodies(host: host)
        try #require(bodies.count == requests.count)
        let update = try #require(JSONSerialization.jsonObject(with: bodies[2]) as? [String: Any])
        #expect(update["body"] as? String == "I can make it.")
        let check = try #require(JSONSerialization.jsonObject(with: bodies[3]) as? [String: Any])
        #expect(check["expected_revision"] as? Int == 2)
        let local = await store.cache.listLocalDrafts(namespace: namespace)
        #expect(local.map(\.id) == ["server"])
    }

    @Test(arguments: ["text", "attachment", "bcc"])
    func reconnectKeepsAnExistingServerReplySeparate(field: String) async throws {
        let host = "existing-reply-\(field).example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "local", namespace: namespace, accountID: "acc-1", threadID: "thr-1",
            replyToMessageID: "msg-1", kind: "reply", to: ["pat@example.com"], bodyMarkdown: "From my phone"
        ))
        let contents = switch field {
        case "text": #""bodyMarkdown":"From the desktop""#
        case "attachment": #""frontmatter":{"attach":["files/train.pdf"]}"#
        default: #""frontmatter":{"bcc":["copy@example.com"]}"#
        }
        StubURLProtocol.stub(host: host, .init(status: 200, body: """
        {"session":{"draftId":"server","draftPath":"reply.md","revision":3,\(contents)}}
        """))
        let model = ComposeModel()
        await model.start(trigger: ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1"), store: store)
        await #expect(throws: ComposeError.self) { try await model.safetyCheck() }
        #expect(model.saveError?.contains("Drafts") == true)
        #expect(model.draftPath == nil)
        let local = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: namespace)
        #expect(local?.id == "local")
        #expect(local?.bodyMarkdown == "From my phone")
        #expect(StubURLProtocol.seen(host: host).compactMap { $0.url?.lastPathComponent } == ["session"])
    }

    @Test(arguments: [true, false])
    func differentReplyToRequiresAChoiceBeforeCheckingOrSending(useServer: Bool) async throws {
        let host = "reply-choice-\(useServer).example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        let trigger = ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1")
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "local", namespace: namespace, accountID: "acc-1", threadID: "thr-1",
            replyToMessageID: "msg-1", kind: "reply_all", to: ["agent@example.com"], bcc: ["copy@example.com"],
            bodyMarkdown: "From the train"
        ))
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "forward", namespace: namespace, accountID: "acc-1", threadID: "thr-1", kind: "forward",
            to: ["other@example.com"], bodyMarkdown: "For someone else"
        ))
        StubURLProtocol.handle(host: host) { request, _ in
            switch request.url?.lastPathComponent {
            case "session":
                .init(status: 200, body: #"{"session":{"draftId":"server","draftPath":"reply.md","revision":4,"frontmatter":{"to":["desk@example.com"],"cc":["team@example.com"]}}}"#)
            case "update":
                .init(status: 200, body: #"{"session":{"draftId":"server","draftPath":"reply.md","revision":5}}"#)
            case "safety-check":
                .init(status: 200, body: #"{"report":{"blocked":false}}"#)
            default:
                .init(status: 404, body: "{}")
            }
        }
        let reply = MailReplyDraft()
        await reply.restore(trigger, store: store)
        let model = try #require(reply.model)
        #expect(model.kind == "reply_all")
        #expect(reply.text == "From the train")
        await #expect(throws: ComposeError.self) { try await model.safetyCheck() }
        #expect(model.showsRecipientReview)
        #expect(model.to == ["agent@example.com"])
        #expect(model.suggestedRecipients?.to == ["desk@example.com"])
        let pending = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: namespace)
        #expect(pending?.id == "local")
        #expect(pending?.serverDraftPath == nil)
        #expect(pending?.serverRevision == nil)
        let resumed = ComposeModel()
        await resumed.start(trigger: trigger, store: store)
        await #expect(throws: ComposeError.self) { try await resumed.deliver(overrideToken: nil, sendAt: nil, doneHere: false) }
        #expect(StubURLProtocol.seen(host: host).compactMap { $0.url?.lastPathComponent } == ["session"])
        resumed.chooseReplyRecipients(useServer: useServer)
        _ = try await resumed.safetyCheck()
        #expect(resumed.suggestedRecipients == nil)
        #expect(resumed.to == [useServer ? "desk@example.com" : "agent@example.com"])
        #expect(resumed.cc == (useServer ? ["team@example.com"] : []))
        #expect(resumed.bcc == ["copy@example.com"])
        #expect(StubURLProtocol.seen(host: host).compactMap { $0.url?.lastPathComponent } == ["session", "session", "update", "safety-check"])
    }

    @Test func approvalOnlyAppliesToTheListThatWasReviewed() async throws {
        let host = "changed-list.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "local", namespace: namespace, accountID: "acc-1", threadID: "thr-1",
            replyToMessageID: "msg-1", kind: "reply", to: ["pat@example.com"], bodyMarkdown: "From the train"
        ))
        let model = ComposeModel()
        await model.start(trigger: ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1"), store: store)
        for address in ["team@example.com", "another@example.com"] {
            StubURLProtocol.stub(host: host, .init(status: 200, body: """
            {"session":{"draftId":"server","draftPath":"reply.md","revision":1,"frontmatter":{"to":["\(address)"]}}}
            """))
            await #expect(throws: ComposeError.self) { try await model.safetyCheck() }
            #expect(model.suggestedRecipients?.to == [address])
            #expect(model.draftPath == nil)
            model.chooseReplyRecipients(useServer: false)
        }
        #expect(StubURLProtocol.seen(host: host).compactMap { $0.url?.lastPathComponent } == ["session", "session"])
    }

    @Test func failedDraftUpdateKeepsTheEditAndStopsBeforeSafetyCheckOrSend() async throws {
        let host = "unsaved-reply.example"
        StubURLProtocol.stub(host: host, .init(status: 503, body: #"{"error":"Unavailable"}"#))
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        let saved = LocalDraftRecord(
            id: "draft-1", namespace: namespace, accountID: "acc-1", threadID: "thr-1",
            replyToMessageID: "msg-1", to: ["pat@example.com"], subject: "Plan", bodyMarkdown: "Old",
            attachmentPaths: [], serverDraftPath: "draft-1.md", serverRevision: 2
        )
        await store.cache.saveLocalDraft(saved)
        let model = ComposeModel()
        await model.start(trigger: ComposeTrigger(kind: "reply", messageID: "msg-1", threadID: "thr-1"), store: store)
        model.to = ["new@example.com"]
        model.cc = ["team@example.com"]
        model.bcc = ["copy@example.com"]
        model.subject = "New plan"
        model.body = "Updated"
        model.attachments = [ComposeAttachment(
            name: "plan.pdf", mimeType: "application/pdf", size: 80,
            state: .uploaded(path: "files/plan.pdf", sizeBytes: 80), data: nil
        )]
        await #expect(throws: ComposeError.self) { try await model.safetyCheck() }
        await #expect(throws: ComposeError.self) { try await model.deliver(overrideToken: nil, sendAt: nil, doneHere: false) }
        let requests = StubURLProtocol.seen(host: host).compactMap { $0.url?.path }
        #expect(requests == Array(repeating: "/api/v1/mail/compose/session/update", count: 2))
        let local = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: namespace)
        #expect(local?.bodyMarkdown == "Updated")
        #expect(local?.hasUnsyncedChanges == true)

        StubURLProtocol.stub(host: host, .init(status: 200, body: """
        {"session":{"draftId":"draft-1","draftPath":"reopened.md","revision":2,"kind":"new","draftIntent":"reply",
        "bodyMarkdown":"Old","frontmatter":{"to":"pat@example.com","subject":"Plan","attach":["old.pdf"]}}}
        """))
        let reopened = ComposeModel()
        await reopened.start(trigger: ComposeTrigger(kind: "new", draftID: "draft-1"), store: store)
        #expect(reopened.to == ["new@example.com"])
        #expect(reopened.cc == ["team@example.com"])
        #expect(reopened.bcc == ["copy@example.com"])
        #expect(reopened.subject == "New plan")
        #expect(reopened.body == "Updated")
        #expect(reopened.uploadedAttachmentPaths == ["files/plan.pdf"])
        #expect(reopened.draftPath == "reopened.md")
        #expect(reopened.kind == "reply")
        #expect(reopened.saveError != nil)
        StubURLProtocol.stub(host: host, .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"reopened.md","revision":3}}"#))
        await reopened.saveNow()
        let updated = await store.cache.loadLocalDraft(forThread: "thr-1", namespace: namespace)
        #expect(updated?.bodyMarkdown == "Updated")
        #expect(updated?.hasUnsyncedChanges == false)
        #expect(updated?.serverRevision == 3)
        #expect(reopened.saveError == nil)
    }

    @Test func reopeningASyncedReplyFromDraftsShowsNewerServerEditsAndKeepsTheConversation() async throws {
        let host = "synced-reply.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "draft-1", namespace: namespace, accountID: "acc-1", threadID: "thr-1",
            replyToMessageID: "msg-1", kind: "reply", to: ["pat@example.com"], bodyMarkdown: "Old",
            attachmentPaths: [], serverDraftPath: "draft.md", serverRevision: 2, hasUnsyncedChanges: false
        ))
        StubURLProtocol.handle(host: host) { request, _ in
            if request.url?.lastPathComponent == "restore" {
                return .init(status: 200, body: """
                {"session":{"draftId":"draft-1","draftPath":"reply.md","revision":3,"kind":"new","draftIntent":"reply_all",
                "bodyMarkdown":"Edited on my Mac","frontmatter":{"to":"pat@example.com","cc":"team@example.com","attach":["plan.pdf"]}}}
                """)
            }
            return .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"reply.md","revision":4}}"#)
        }
        let model = ComposeModel()
        await model.start(trigger: ComposeTrigger(kind: "new", draftID: "draft-1"), store: store)
        #expect(model.body == "Edited on my Mac")
        #expect(model.cc == ["team@example.com"])
        #expect(model.kind == "reply_all")
        #expect(model.uploadedAttachmentPaths == ["plan.pdf"])
        #expect(model.saveError == nil)
        await model.saveNow()
        let reply = MailReplyDraft()
        await reply.restore(ComposeTrigger(kind: "reply", messageID: "msg-2", threadID: "thr-1"), store: store)
        #expect(reply.text == "Edited on my Mac")
        #expect(reply.model?.replyToMessageID == "msg-1")
        #expect(reply.model?.kind == "reply_all")
        #expect(reply.model?.cc == ["team@example.com"])
    }

    @Test func aNewerServerDraftStaysSeparateFromUnsentPhoneEdits() async throws {
        let host = "conflicting-reply.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        await store.cache.saveLocalDraft(LocalDraftRecord(
            id: "draft-1", namespace: namespace, accountID: "acc-1", threadID: "thr-1", kind: "reply",
            to: ["pat@example.com"], bodyMarkdown: "Phone text", attachmentPaths: [],
            serverDraftPath: "draft.md", serverRevision: 2, hasUnsyncedChanges: true
        ))
        StubURLProtocol.stub(host: host, .init(status: 200, body: """
        {"session":{"draftId":"draft-1","draftPath":"new.md","revision":3,"kind":"new","draftIntent":"reply_all",
        "bodyMarkdown":"Desktop text","frontmatter":{"cc":"team@example.com","attach":["new.pdf"]}}}
        """))
        let model = ComposeModel()
        await model.start(trigger: ComposeTrigger(kind: "new", draftID: "draft-1"), store: store)
        #expect(model.body == "Phone text")
        #expect(model.revision == 2)
        #expect(model.cc.isEmpty)
        #expect(model.uploadedAttachmentPaths.isEmpty)
        #expect(model.saveError?.contains("server draft changed") == true)
        await #expect(throws: ComposeError.self) { try await model.safetyCheck() }
        await model.discard()
        #expect(StubURLProtocol.seen(host: host).compactMap { $0.url?.lastPathComponent } == ["restore"])
    }

    @Test func aConflictDuringEditingOnlyDiscardsThePhoneCopy() async throws {
        let host = "concurrent-draft.example"
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }
        let namespace = try #require(store.credentials?.cacheNamespace)
        StubURLProtocol.handle(host: host) { request, _ in
            if request.url?.lastPathComponent == "restore" {
                return .init(status: 200, body: #"{"session":{"draftId":"draft-1","draftPath":"reply.md","revision":2,"bodyMarkdown":"Old"}}"#)
            }
            return .init(status: 409, body: #"{"error":"Newer draft","code":"draft_revision_conflict"}"#)
        }
        let model = ComposeModel()
        await model.start(trigger: ComposeTrigger(kind: "new", draftID: "draft-1"), store: store)
        model.body = "Phone edit"
        await model.saveNow()
        #expect(model.serverDraftChanged)
        let saved = await store.cache.listLocalDrafts(namespace: namespace)
        #expect(saved.first?.bodyMarkdown == "Phone edit")
        #expect(saved.first?.hasUnsyncedChanges == true)
        await #expect(throws: ComposeError.self) { try await model.safetyCheck() }
        await model.discard()
        let remaining = await store.cache.listLocalDrafts(namespace: namespace)
        #expect(remaining.isEmpty)
        #expect(StubURLProtocol.seen(host: host).compactMap { $0.url?.lastPathComponent } == ["restore", "update"])
    }

    private static func sampleMessages(threadID: String, personEmail: String) -> MxrMessagesData {
        let topic = MxrMessagesTopic(
            account_id: "acc-1",
            thread_id: threadID,
            subject: "Launch",
            state: "your_turn",
            last_at: Date(),
            message_ids: ["msg-1"],
            reply_to_message_id: "msg-1"
        )
        let row = MxrMessagesRow(
            id: "person:\(personEmail)",
            account_id: "acc-1",
            band: "your_turn",
            title: "Pat",
            person: MxrPersonRef(id: personEmail, name: "Pat", addresses: [personEmail]),
            your_turn: true,
            last_at: Date(),
            preview: MxrMessagesPreview(kind: "latest", text: "Can you ship today?", message_id: "msg-1"),
            topics: [topic]
        )
        return MxrMessagesData(your_turn: [row], row_count: 1, thread_count: 1)
    }

    private nonisolated static let waitingPeopleJSON = """
    {
      "messages": {
        "your_turn": [{
          "id": "person:pat@example.com",
          "account_id": "acc-1",
          "band": "your_turn",
          "title": "Pat",
          "person": {"id": "pat@example.com", "name": "Pat", "addresses": ["pat@example.com"]},
          "your_turn": true,
          "last_at": "2026-12-16T08:37:11Z",
          "topics": [{
            "account_id": "acc-1",
            "thread_id": "thr-1",
            "subject": "Launch",
            "state": "your_turn",
            "last_at": "2026-12-16T08:37:11Z",
            "message_count": 1,
            "message_ids": ["msg-1"],
            "reply_to_message_id": "msg-1"
          }]
        }],
        "pinned": [],
        "recent": [],
        "quiet": [],
        "row_count": 1,
        "thread_count": 1
      }
    }
    """

    private nonisolated static let clearedPeopleJSON = """
    {"messages": {"your_turn": [], "pinned": [], "recent": [], "quiet": [], "row_count": 0, "thread_count": 0}}
    """

    private nonisolated static func defaultReply(for request: URLRequest, isSent: Bool) -> StubURLProtocol.Reply {
        let path = request.url?.path ?? ""
        switch path {
        case "/api/v1/mail/scheduled-sends":
            return .init(status: 200, body: #"{"ok": true}"#)
        case "/api/v1/mail/compose/session/send":
            return .init(status: 200, body: #"{"ok": true, "state": "accepted", "draft_id": "draft-1", "message_id": "msg-sent"}"#)
        case "/api/v1/mail/people":
            return .init(status: 200, body: isSent ? clearedPeopleJSON : waitingPeopleJSON)
        case "/api/v1/mail/now":
            return .init(status: 200, body: #"{"now": {"people": {"rows": [], "total": 0, "split": {"write_with": 0, "others": 0}}, "due_soon": {"todos": [], "total": 0}}}"#)
        case "/api/v1/mail/mailbox":
            return .init(status: 200, body: #"{"mailbox": {"lens": "inbox", "view": "threads", "counts": {"total": 0, "unread": 0}, "has_more": false, "groups": []}}"#)
        case "/api/v1/mail/drafts":
            return .init(status: 200, body: #"{"drafts": []}"#)
        case "/api/v1/mail/freshness":
            return .init(status: 200, body: #"{"freshness": {"status": "fresh", "accounts": []}}"#)
        case "/api/v1/mail/threads/thr-1":
            return .init(status: 200, body: #"{"thread": {"id": "thr-1", "account_id": "acc-1", "subject": "Launch"}, "messages": [], "bodies": []}"#)
        case "/api/v1/platform/accounts":
            return .init(status: 200, body: #"{"accounts": []}"#)
        case "/api/v1/mail/arrivals":
            return .init(status: 200, body: #"{"arrivals": {"not_sure": []}}"#)
        case "/api/v1/mail/codes":
            return .init(status: 200, body: #"{"codes": []}"#)
        default:
            if path.hasPrefix("/api/v1/mail/scheduled-sends/") {
                return .init(status: 200, body: #"{"ok": true}"#)
            }
            return .init(status: 200, body: "{}")
        }
    }

    @Test func undoWindowReleasesHoldSendsImmediatelyAndRefreshesInboxAndThread() async throws {
        let host = "held-send-\(UUID().uuidString.lowercased()).example"
        let sent = OSAllocatedUnfairLock(initialState: false)
        StubURLProtocol.handle(host: host) { request, _ in
            if request.httpMethod == "POST", request.url?.path == "/api/v1/mail/compose/session/send" {
                sent.withLock { $0 = true }
            }
            return Self.defaultReply(for: request, isSent: sent.withLock { $0 })
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 10)
        defer { try? FileManager.default.removeItem(at: dir) }

        let initialRevision = store.mailRevision
        let countdown = try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: "/tmp/draft-1.md",
                draftID: "draft-1",
                accountID: "acc-1",
                expectedRevision: 3,
                threadID: "thr-1",
                replyToMessageID: "msg-1",
                reopenKind: "reply",
                label: "Pat",
                sendingMessage: "Sending to Pat",
                sentMessage: "Sent to Pat",
                undoDelayOverride: .milliseconds(25)
            ),
            store: store
        )

        #expect(store.messagesData?.your_turn.isEmpty == true)
        #expect(store.messagesData?.recent.first?.id == "person:pat@example.com")
        #expect(store.activeToast?.isUndoSendCountdown == true)

        await countdown?.value

        let seen = StubURLProtocol.seen(host: host)
        let actions = seen.map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        let holdIndex = actions.firstIndex(of: "POST /api/v1/mail/scheduled-sends")
        let releaseIndex = actions.firstIndex(of: "DELETE /api/v1/mail/scheduled-sends/draft-1")
        let sendIndex = actions.firstIndex(of: "POST /api/v1/mail/compose/session/send")

        #expect(holdIndex != nil)
        #expect(releaseIndex != nil)
        #expect(sendIndex != nil)
        if let holdIndex, let releaseIndex, let sendIndex {
            #expect(holdIndex < releaseIndex)
            #expect(releaseIndex < sendIndex)
        }
        #expect(actions.contains("GET /api/v1/mail/people"))
        #expect(actions.contains("GET /api/v1/mail/threads/thr-1"))
        #expect(store.mailRevision > initialRevision)
        #expect(store.activeToast?.message == "Sent to Pat")
    }

    @Test func undoDuringCountdownCancelsHoldRestoresInboxAndSkipsSend() async throws {
        let host = "held-undo-\(UUID().uuidString.lowercased()).example"
        StubURLProtocol.handle(host: host) { request, _ in
            Self.defaultReply(for: request, isSent: false)
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 10)
        defer { try? FileManager.default.removeItem(at: dir) }

        let countdown = try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: "/tmp/draft-1.md",
                draftID: "draft-1",
                accountID: "acc-1",
                expectedRevision: 3,
                threadID: "thr-1",
                replyToMessageID: "msg-1",
                reopenKind: "reply",
                label: "Pat",
                sendingMessage: "Sending to Pat",
                sentMessage: "Sent to Pat",
                undoReopensCompose: true,
                undoDelayOverride: .seconds(5)
            ),
            store: store
        )

        #expect(store.messagesData?.your_turn.isEmpty == true)
        await store.activeToast?.onUndo?()
        await countdown?.value

        let paths = StubURLProtocol.seen(host: host).map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        #expect(paths.contains("DELETE /api/v1/mail/scheduled-sends/draft-1"))
        #expect(!paths.contains("POST /api/v1/mail/compose/session/send"))
        #expect(store.messagesData?.your_turn.count == 1)
        #expect(store.activeCompose?.draftID == "draft-1")
    }

    @Test func externalCancel404SkipsSendAndRestoresInbox() async throws {
        let host = "held-404-\(UUID().uuidString.lowercased()).example"
        StubURLProtocol.handle(host: host) { request, _ in
            if request.httpMethod == "DELETE", request.url?.path == "/api/v1/mail/scheduled-sends/draft-1" {
                return .init(status: 404, body: #"{"error": "Send not scheduled"}"#)
            }
            return Self.defaultReply(for: request, isSent: false)
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 10)
        defer { try? FileManager.default.removeItem(at: dir) }

        let countdown = try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: "/tmp/draft-1.md",
                draftID: "draft-1",
                accountID: "acc-1",
                expectedRevision: 3,
                threadID: "thr-1",
                replyToMessageID: "msg-1",
                reopenKind: "reply",
                label: "Pat",
                sendingMessage: "Sending to Pat",
                sentMessage: "Sent to Pat",
                undoDelayOverride: .milliseconds(25)
            ),
            store: store
        )
        await countdown?.value

        let paths = StubURLProtocol.seen(host: host).map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        #expect(!paths.contains("POST /api/v1/mail/compose/session/send"))
        #expect(store.messagesData?.your_turn.count == 1)
        #expect(store.activeToast?.message == "Not sent. The draft is in Drafts.")
    }

    @Test func daemonAlreadyStarted422RefreshesWithoutResending() async throws {
        let host = "held-422-\(UUID().uuidString.lowercased()).example"
        StubURLProtocol.handle(host: host) { request, _ in
            if request.httpMethod == "DELETE", request.url?.path == "/api/v1/mail/scheduled-sends/draft-1" {
                return .init(status: 422, body: #"{"error": "Scheduled send already started"}"#)
            }
            return Self.defaultReply(for: request, isSent: true)
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 10)
        defer { try? FileManager.default.removeItem(at: dir) }

        let initialRevision = store.mailRevision
        let countdown = try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: "/tmp/draft-1.md",
                draftID: "draft-1",
                accountID: "acc-1",
                expectedRevision: 3,
                threadID: "thr-1",
                replyToMessageID: "msg-1",
                reopenKind: "reply",
                label: "Pat",
                sendingMessage: "Sending to Pat",
                sentMessage: "Sent to Pat",
                undoDelayOverride: .milliseconds(25)
            ),
            store: store
        )
        await countdown?.value

        let paths = StubURLProtocol.seen(host: host).map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        #expect(!paths.contains("POST /api/v1/mail/compose/session/send"))
        #expect(paths.contains("GET /api/v1/mail/people"))
        #expect(store.mailRevision > initialRevision)
        #expect(store.activeToast?.message == "Sent to Pat")
    }

    @Test func immediateSendWhenUndoDisabledSendsAndRefreshesInbox() async throws {
        let host = "held-immediate-\(UUID().uuidString.lowercased()).example"
        StubURLProtocol.handle(host: host) { request, _ in
            Self.defaultReply(for: request, isSent: true)
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 0)
        defer { try? FileManager.default.removeItem(at: dir) }

        let initialRevision = store.mailRevision
        let task = try await HeldSendDelivery.deliver(
            HeldSendDelivery.Request(
                draftPath: "/tmp/draft-1.md",
                draftID: "draft-1",
                accountID: "acc-1",
                expectedRevision: 3,
                threadID: "thr-1",
                replyToMessageID: "msg-1",
                reopenKind: "reply",
                label: "Pat",
                sendingMessage: "Sending to Pat",
                sentMessage: "Sent to Pat"
            ),
            store: store
        )
        #expect(task == nil)

        let paths = StubURLProtocol.seen(host: host).map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        #expect(!paths.contains("POST /api/v1/mail/scheduled-sends"))
        #expect(paths.contains("POST /api/v1/mail/compose/session/send"))
        #expect(paths.contains("GET /api/v1/mail/people"))
        #expect(paths.contains("GET /api/v1/mail/threads/thr-1"))
        #expect(store.mailRevision > initialRevision)
        #expect(store.messagesData?.your_turn.isEmpty == true)
    }

    @Test func sseOperationCompletedForSendRecoveryRefreshesInboxAndBumpsRevision() async throws {
        let host = "held-sse-\(UUID().uuidString.lowercased()).example"
        StubURLProtocol.handle(host: host) { request, _ in
            Self.defaultReply(for: request, isSent: true)
        }
        let (store, dir) = Self.makeStore(host: host, undoSeconds: 10)
        defer { try? FileManager.default.removeItem(at: dir) }

        let initialRevision = store.mailRevision
        let raw = Data(#"{"event":"OperationCompleted","operation":"send_recovery","account_id":"acc-1"}"#.utf8)
        let ev = try MxrJSON.makeDecoder().decode(MxrDaemonEvent.self, from: raw)
        #expect(ev.operation == "send_recovery")

        await store.handleSSEUpdate(.event(cursor: "1", event: ev))

        let paths = StubURLProtocol.seen(host: host).map { "\($0.httpMethod ?? "") \($0.url?.path ?? "")" }
        #expect(paths.contains("GET /api/v1/mail/people"))
        #expect(store.mailRevision > initialRevision)
    }
}
