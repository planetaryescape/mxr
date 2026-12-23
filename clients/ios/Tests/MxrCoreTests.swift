import Foundation
import Testing
@testable import Mxr

struct MxrSignInCodeTests {
    @Test func codeLeavesAtExpiryAndClipboardNeverOutlivesIt() throws {
        let code = try #require(SampleMailboxProvider.codes().first)
        let expiry = code.expires_at
        #expect(code.copyDeadline(at: expiry.addingTimeInterval(-400)) == expiry.addingTimeInterval(-220))
        #expect(code.copyDeadline(at: expiry.addingTimeInterval(-8)) == expiry)
        #expect(code.copyDeadline(at: expiry) == nil)
        #expect(code.copyDeadline(at: expiry.addingTimeInterval(1)) == nil)
    }

    @Test(arguments: [(false, "123456"), (true, " \n")])
    func unavailableCodesCannotBeCopied(current: Bool, value: String) {
        let now = Date.now
        let code = MxrOneTimeCode(
            code: value, current: current, expires_at: now.addingTimeInterval(60), received_at: now,
            sender_name: "Service", sender_host: "example.com", sender_email: "service@example.com",
            subject: "Sign in", account_id: "account", message_id: "message", thread_id: "thread"
        )
        #expect(code.copyDeadline(at: now) == nil)
    }
}

struct MxrAttachmentDownloadTests {
    private func client(host: String, limit: Int, fault: String = "") -> MxrAPIClient {
        let bytes = Data("abcde".utf8)
        let digest = MxrAPIClient.buildAttachmentChunkPlan(data: bytes, resourceID: "test", chunkSize: 3).sha256Hex
        StubURLProtocol.handle(host: host) { request, _ in
            guard let url = request.url else { return .init(status: 400, body: "{}") }
            if url.lastPathComponent == "metadata" {
                return .init(status: 200, body: """
                {"message_id":"m","attachment_id":"a","filename":"note.txt","mime_type":"text/plain",
                 "length_bytes":5,"max_chunk_bytes":\(limit),"sha256":"\(digest)"}
                """)
            }
            let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
            guard let offset = Int(query.first { $0.name == "offset" }?.value ?? ""),
                  let length = Int(query.first { $0.name == "length" }?.value ?? ""),
                  length > 0, length <= limit, offset + length <= bytes.count else {
                return .init(status: 422, body: "{}")
            }
            var part = bytes.subdata(in: offset..<(offset + length))
            if fault == "short" { part.removeLast() }
            if fault == "corrupt" { part[0] = 0 }
            return .init(status: 200, body: """
            {"message_id":"m","attachment_id":"a","offset":\(fault == "offset" ? offset + 1 : offset),"data_base64":"\(part.base64EncodedString())"}
            """)
        }
        let credentials = MxrCredentials(serverURL: "https://\(host)", accessToken: "test-token", deviceName: "Test")
        return MxrAPIClient(credentials: credentials, protocolClasses: [StubURLProtocol.self])
    }

    @Test(arguments: [262144, 3])
    func requestsOnlyRemainingBytes(limit: Int) async throws {
        let host = "download-\(limit).example"
        let api = client(host: host, limit: limit)
        let (data, filename, _) = try await api.downloadAttachment(messageID: "m", attachmentID: "a")
        #expect(data == Data("abcde".utf8))
        #expect(filename == "note.txt")
        #expect(StubURLProtocol.seen(host: host).count == (limit == 3 ? 3 : 2))
    }

    @Test(arguments: ["short", "corrupt", "offset", "zero"])
    func rejectsInvalidTransfers(fault: String) async {
        let api = client(host: "invalid-\(fault).example", limit: fault == "zero" ? 0 : 3, fault: fault)
        await #expect(throws: MxrAPIError.self) {
            _ = try await api.downloadAttachment(messageID: "m", attachmentID: "a")
        }
    }

    @Test func stagedFileGoesAwayWhenTheReaderReleasesIt() throws {
        var item: StagedMailAttachment? = try StagedMailAttachment(data: Data("hello".utf8), name: "../plan.txt")
        let url = try #require(item?.url)
        #expect(url.lastPathComponent == ".._plan.txt")
        #expect(FileManager.default.fileExists(atPath: url.path))
        item = nil
        #expect(!FileManager.default.fileExists(atPath: url.deletingLastPathComponent().path))
    }

    @Test func cancellingExportRemovesOnlyTheStagedCopyWhileTheReaderIsOpen() throws {
        let data = Data("invoice".utf8)
        let staged = try StagedMailAttachment(data: data, name: "invoice.pdf")
        let other = try StagedMailAttachment(data: data, name: "invoice.pdf")
        staged.discard()
        #expect(!FileManager.default.fileExists(atPath: staged.url.deletingLastPathComponent().path))
        #expect(try Data(contentsOf: other.url) == data)
    }

    @Test func aFreshLaunchClearsAbandonedAttachmentsAndKeepsOtherFiles() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let data = Data("sample".utf8)
        let item = try StagedMailAttachment(data: data, name: "sample.txt", in: root)
        let other = root.appendingPathComponent("unrelated.txt")
        try data.write(to: other)
        StagedMailAttachment.clearTemporaryCopies(in: root)
        #expect(!FileManager.default.fileExists(atPath: item.url.path))
        #expect(try Data(contentsOf: other) == data)
    }
}

struct MxrWireDecodingTests {
    private func fixtureData(_ name: String) throws -> Data {
        let bundle = Bundle(for: BundleFinder.self)
        if let url = bundle.url(forResource: name, withExtension: "json", subdirectory: "Fixtures")
            ?? bundle.url(forResource: name, withExtension: "json") {
            return try Data(contentsOf: url)
        }
        let fallback = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("Fixtures")
            .appendingPathComponent("\(name).json")
        return try Data(contentsOf: fallback)
    }

    @Test func decodesLiveMxrFixtures() throws {
        let decoder = MxrJSON.makeDecoder()

        let health = try decoder.decode(MxrHealthResponse.self, from: fixtureData("health"))
        #expect(health.protocol_version >= MxrAPIClient.minSupportedProtocol)

        let ready = try decoder.decode(MxrRemoteReadyResponse.self, from: fixtureData("ready"))
        #expect(!ready.workspace.workspace_id.isEmpty)
        #expect(ready.capabilities.contains("mail_read"))

        let accounts = try decoder.decode(MxrAccountsEnvelope.self, from: fixtureData("accounts"))
        #expect(!accounts.accounts.isEmpty)
        #expect(accounts.accounts.first?.color_slot != nil)

        let freshness = try decoder.decode(MxrFreshnessEnvelope.self, from: fixtureData("freshness"))
        #expect(!freshness.freshness.accounts.isEmpty)

        let rail = try decoder.decode(MxrRailEnvelope.self, from: fixtureData("rail"))
        #expect(!rail.rail.entries.isEmpty)

        let now = try decoder.decode(MxrNowEnvelope.self, from: fixtureData("now"))
        #expect(!now.now.header.isEmpty)

        let arrivals = try decoder.decode(MxrArrivalsEnvelope.self, from: fixtureData("arrivals"))
        #expect(!arrivals.arrivals.line.isEmpty)

        let people = try decoder.decode(MxrMessagesEnvelope.self, from: fixtureData("people"))
        #expect(!people.messages.header.isEmpty)

        let todos = try decoder.decode(MxrTodoRunwayEnvelope.self, from: fixtureData("todos"))
        #expect(!todos.runway.header.isEmpty)

        let updates = try decoder.decode(MxrUpdatesEnvelope.self, from: fixtureData("updates"))
        #expect(!updates.digest.header.isEmpty)

        let reading = try decoder.decode(MxrReadingEnvelope.self, from: fixtureData("reading"))
        #expect(!reading.edition.header.isEmpty)

        let records = try decoder.decode(MxrRecordLedgerEnvelope.self, from: fixtureData("records"))
        #expect(!records.ledger.header.isEmpty)

        let subs = try decoder.decode(MxrRecordSubscriptionsEnvelope.self, from: fixtureData("records_subs"))
        #expect(!subs.subscriptions.header.isEmpty)

        let inbox = try decoder.decode(MxrMailboxResponse.self, from: fixtureData("mailbox_inbox"))
        #expect(!inbox.mailbox.groups.isEmpty)

        let thread = try decoder.decode(MxrThreadResponse.self, from: fixtureData("thread"))
        #expect(!thread.messages.isEmpty)

        let search = try decoder.decode(MxrSearchPage.self, from: fixtureData("search"))
        #expect(search.total >= 0)

        let saved = try decoder.decode(MxrSavedSearchesEnvelope.self, from: fixtureData("saved_searches"))
        #expect(!saved.searches.isEmpty)

        let snoozed = try decoder.decode(MxrSnoozedEnvelope.self, from: fixtureData("snoozed"))
        #expect(!snoozed.snoozed.isEmpty)

        let presets = try decoder.decode(MxrSnoozePresetsEnvelope.self, from: fixtureData("snooze_presets"))
        #expect(!presets.presets.isEmpty)

        let changes = try decoder.decode(MxrChangesResponse.self, from: fixtureData("changes"))
        #expect(!changes.cursor.isEmpty)
    }

    @Test func cacheStoreRoundTripsSnapshotsFTSAndOutbox() async {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let store = MxrCacheStore(directory: dir)
        let ns = "https://mxr.example::ws1::1"

        let sample = SampleMailboxProvider.nowData()
        await store.saveSnapshot(sample, key: "now", namespace: ns)
        let loaded = await store.loadSnapshot(MxrNowData.self, key: "now", namespace: ns)
        #expect(loaded?.value.headline == sample.headline)

        let inboxRows = SampleMailboxProvider.mailboxInbox().mailbox.groups.flatMap(\.rows)
        await store.indexMessages(inboxRows, namespace: ns)
        let hits = await store.searchOffline(query: "RustConf", namespace: ns)
        #expect(hits.count == 1)
        #expect(hits.first?.threadID == "thr-pat-rustconf")

        let action = PendingActionRecord(namespace: ns, kind: "archive", payloadJSON: "[\"m1\"]")
        await store.enqueueAction(action)
        let pending = await store.listPendingActions(namespace: ns)
        #expect(pending.count == 1)
        await store.removePendingAction(id: action.id)
        let afterRemove = await store.listPendingActions(namespace: ns)
        #expect(afterRemove.isEmpty)
        try? FileManager.default.removeItem(at: dir)
    }

    @Test func htmlAnalysisBlocksTrackersAndRewritesCID() {
        let raw = """
        <table width="600"><tr><td>
        <script>alert(1)</script>
        <img src="https://track.hubspot.com/open.gif" width="1" height="1" />
        <img src="cid:hero@mail" />
        <div class="gmail_quote">Earlier quoted text</div>
        </td></tr></table>
        """
        let result = EmailHTMLAnalysis.analyze(rawHTML: raw, allowRemoteImages: false, showQuotedText: false)
        #expect(result.isComplexHTML)
        #expect(result.trackerCount == 1)
        #expect(result.blockedHosts.contains("track.hubspot.com"))
        #expect(result.hasQuotedText)
        #expect(!result.sanitizedHTML.contains("<script"))
        #expect(result.sanitizedHTML.contains("mxr-cid://asset/hero@mail"))
    }

    @Test func accessKeyValidationCatchesInvalidShapes() {
        #expect(MxrAPIClient.validateAccessKeyShape("") != nil)
        #expect(MxrAPIClient.validateAccessKeyShape("browser:123:" + String(repeating: "a", count: 64)) != nil)
        #expect(MxrAPIClient.validateAccessKeyShape("client-1:short") != nil)
        #expect(MxrAPIClient.validateAccessKeyShape("client-1:" + String(repeating: "a", count: 64)) == nil)
    }

    @Test func attachmentChunkPlanSplitsBytesAndComputesSHA256() {
        let payload = Data("hello mxr attachment".utf8)
        let plan = MxrAPIClient.buildAttachmentChunkPlan(data: payload, resourceID: "res-1", chunkSize: 8)
        #expect(plan.resourceID == "res-1")
        #expect(plan.totalBytes == UInt64(payload.count))
        #expect(plan.sha256Hex.count == 64)
        #expect(plan.chunks.count == 3)
        #expect(plan.chunks.map(\.offset) == [0, 8, 16])
        var rebuilt = Data()
        for chunk in plan.chunks {
            if let decoded = Data(base64Encoded: chunk.base64) {
                rebuilt.append(decoded)
            }
        }
        #expect(rebuilt == payload)
    }

    @Test func notificationCandidateDiffFiltersSeenAndRespectsPreferences() {
        let now = SampleMailboxProvider.nowData()
        let codes = SampleMailboxProvider.codes()
        let all = MXNotificationManager.collectNewCandidates(
            from: now,
            codes: codes,
            preferences: MXNotificationPreferences(peopleEnabled: true, todosEnabled: true, codesEnabled: true),
            seenIDs: []
        )
        #expect(all.contains(where: { $0.category == "person" }))
        #expect(all.contains(where: { $0.category == "todo" }))
        #expect(all.contains(where: { $0.category == "code" }))

        let seen = Set(all.map(\.id))
        let secondPass = MXNotificationManager.collectNewCandidates(
            from: now,
            codes: codes,
            preferences: MXNotificationPreferences(peopleEnabled: true, todosEnabled: true, codesEnabled: true),
            seenIDs: seen
        )
        #expect(secondPass.isEmpty)

        let peopleOnly = MXNotificationManager.collectNewCandidates(
            from: now,
            codes: codes,
            preferences: MXNotificationPreferences(peopleEnabled: true, todosEnabled: false, codesEnabled: false),
            seenIDs: []
        )
        #expect(!peopleOnly.isEmpty)
        #expect(peopleOnly.allSatisfy { $0.category == "person" })
    }

    @Test func notificationPreferencesDefaultQuietAndEncodeServerKeys() throws {
        let defaults = MXNotificationPreferences()
        #expect(defaults.peopleEnabled)
        #expect(defaults.todosEnabled)
        #expect(defaults.importantEnabled)
        #expect(!defaults.codesEnabled)
        #expect(!defaults.updatesEnabled)
        #expect(!defaults.readingEnabled)
        #expect(!defaults.otherMailEnabled)

        let custom = MXNotificationPreferences(
            peopleEnabled: true,
            todosEnabled: false,
            importantEnabled: false,
            codesEnabled: true,
            updatesEnabled: true,
            readingEnabled: false,
            otherMailEnabled: true
        )
        let data = try JSONEncoder().encode(custom)
        let json = try JSONSerialization.jsonObject(with: data) as? [String: Bool]
        #expect(json?["people"] == true)
        #expect(json?["todos"] == false)
        #expect(json?["important"] == false)
        #expect(json?["codes"] == true)
        #expect(json?["updates"] == true)
        #expect(json?["reading"] == false)
        #expect(json?["other_mail"] == true)

        let decoded = try JSONDecoder().decode(MXNotificationPreferences.self, from: data)
        #expect(decoded == custom)

        let partial = Data("{\"updates\":true}".utf8)
        let decodedPartial = try JSONDecoder().decode(MXNotificationPreferences.self, from: partial)
        #expect(decodedPartial.peopleEnabled)
        #expect(decodedPartial.todosEnabled)
        #expect(decodedPartial.importantEnabled)
        #expect(!decodedPartial.codesEnabled)
        #expect(decodedPartial.updatesEnabled)
        #expect(!decodedPartial.readingEnabled)
        #expect(!decodedPartial.otherMailEnabled)
    }

    @Test func notificationCandidatesCoverBreakthroughsUpdatesReadingOtherMailAndOverflowPeople() {
        let breakthrough = MxrNowBreakthrough(
            account_id: "acc1",
            message_id: "m-flight",
            thread_id: "th-flight",
            sender_email: "alerts@airline.example",
            sender_name: "Lufthansa",
            subject: "Flight LH402 cancelled",
            why: "Flight cancellation needs rebooking"
        )
        let now = MxrNowData(
            breakthroughs: [breakthrough],
            unaccounted: MxrUnaccountedInbox(unread_count: 1, inbox_unread_total: 2, sample_senders: ["Other"])
        )
        let extraPerson = MxrMessagesRow(
            id: "person:extra",
            account_id: "acc1",
            band: "your_turn",
            title: "Thabo",
            person: MxrPersonRef(id: "p-extra", name: "Thabo", addresses: ["thabo@example.com"]),
            your_turn: true,
            last_at: .now,
            preview: MxrMessagesPreview(kind: "ask", text: "Can you review this today?"),
            topics: [MxrMessagesTopic(
                account_id: "acc1",
                thread_id: "th-thabo",
                subject: "Review",
                last_at: .now,
                reply_to_message_id: "m-thabo"
            )]
        )
        let messages = MxrMessagesData(your_turn: [extraPerson])
        let updateLine = MxrUpdateLine(
            id: "u-since",
            section: "routine",
            account_id: "acc1",
            source_key: "ci.example",
            source_name: "CI",
            fact: "Deploy succeeded",
            count: 1,
            message_ids: ["m-ci"],
            thread_ids: ["th-ci"],
            latest_message_id: "m-ci",
            latest_thread_id: "th-ci",
            unread: true
        )
        let updates = MxrUpdatesDigestData(
            since: MxrUpdatesSince(label: "Arriving for 16:30", message_count: 1, source_count: 1, lines: [updateLine])
        )
        let readingItem = MxrReadingItem(
            item_key: "issue:r1",
            account_id: "acc1",
            message_id: "m-read",
            thread_id: "th-read",
            title: "Weekly Essay",
            source: "Substack",
            sender_email: "news@substack.example"
        )
        let reading = MxrReadingEditionData(
            bands: [MxrReadingBandGroup(band: "today", label: "Today", items: [readingItem])]
        )
        let otherRow = MxrMessageRow(
            id: "m-other",
            account_id: "acc1",
            thread_id: "th-other",
            sender: "Support",
            subject: "Case update",
            snippet: "We updated your case",
            date: .now,
            unread: true
        )

        let all = MXNotificationManager.collectNewCandidates(
            from: now,
            messages: messages,
            updates: updates,
            reading: reading,
            inboxRows: [otherRow],
            preferences: MXNotificationPreferences(
                peopleEnabled: true,
                todosEnabled: false,
                importantEnabled: true,
                codesEnabled: false,
                updatesEnabled: true,
                readingEnabled: true,
                otherMailEnabled: true
            ),
            seenIDs: []
        )
        #expect(all.contains(where: { $0.category == "important" && $0.id == "important:m-flight" }))
        #expect(all.contains(where: { $0.category == "person" && $0.id == "person:th-thabo" }))
        #expect(all.contains(where: { $0.category == "update" && $0.id == "update:u-since" }))
        #expect(all.contains(where: { $0.category == "reading" && $0.id == "reading:issue:r1" }))
        #expect(all.contains(where: { $0.category == "other" && $0.id == "other:th-other" }))
    }

    @Test func newSafetyNetPayloadsDecodeLiveShapes() throws {
        let nowJSON = """
        {
          "generated_at": "2026-12-21T12:00:00Z",
          "people": {"rows": [], "total": 0, "split": {"write_with": 0, "others": 0}},
          "due_soon": {"todos": [], "total": 0},
          "breakthroughs": [{
            "account_id": "acc1",
            "message_id": "m1",
            "thread_id": "th1",
            "sender_email": "alerts@bank.example",
            "sender_name": "Bank",
            "subject": "Fraud alert",
            "date": "2026-12-21T11:55:00Z",
            "home": "updates",
            "level": "urgent",
            "why": "Possible unauthorised transaction",
            "source": "rule",
            "unread": true
          }],
          "unaccounted": {
            "unread_count": 3,
            "inbox_unread_total": 5,
            "sample_senders": ["GitLab", "Stripe"],
            "sample_subjects": ["Invoice"]
          },
          "headline": "1 important email",
          "item_count": 1
        }
        """
        let decodedNow = try MxrJSON.makeDecoder().decode(MxrNowData.self, from: Data(nowJSON.utf8))
        #expect(decodedNow.breakthroughs.count == 1)
        #expect(decodedNow.breakthroughs[0].level == "urgent")
        let unaccounted = try #require(decodedNow.unaccounted)
        #expect(unaccounted.unread_count == 3)
        #expect(unaccounted.sample_senders == ["GitLab", "Stripe"])

        let arrivalsJSON = """
        {
          "generated_at": "2026-12-21T12:00:00Z",
          "since": "2026-12-21T00:00:00Z",
          "until": "2026-12-21T12:00:00Z",
          "total": 4,
          "not_sure": [],
          "not_sure_pending_total": 7
        }
        """
        let decodedArrivals = try MxrJSON.makeDecoder().decode(MxrArrivalsData.self, from: Data(arrivalsJSON.utf8))
        #expect(decodedArrivals.not_sure_pending_total == 7)
    }

    @MainActor
    @Test func mailboxCacheCapsNonInboxLensesAndClearsOnMemoryWarning() {
        let store = AppStore(loadSavedCredentials: false)
        let page = SampleMailboxProvider.mailboxInbox()
        store.storeMailboxPage(page, forKey: "inbox")
        for idx in 1...6 {
            store.storeMailboxPage(page, forKey: "label:l\(idx)")
        }
        #expect(store.mailboxCache["inbox"] != nil)
        #expect(store.mailboxCache.count == 5)
        #expect(store.mailboxCache["label:l1"] == nil)
        #expect(store.mailboxCache["label:l6"] != nil)

        store.handleMemoryWarning()
        #expect(store.mailboxCache["inbox"] != nil)
        #expect(store.mailboxCache.count == 1)
    }

    @Test func readingItemAndMarginaliaSendDecodeServerPayload() throws {
        let raw = """
        {
          "send": {
            "item_key": "issue:m1",
            "dry_run": false,
            "host": "reader.example.com",
            "title": "Deep Dive",
            "view": "issue",
            "bytes": 4200,
            "already_sent": false,
            "marginalia": {
              "article_id": "art_42",
              "read_url": "https://reader.example.com/read/art_42",
              "sent_at": "2026-12-18T16:00:00Z"
            },
            "copy": "Sent to Marginalia."
          }
        }
        """
        let env = try MxrJSON.makeDecoder().decode(MxrMarginaliaSendEnvelope.self, from: Data(raw.utf8))
        #expect(env.send.item_key == "issue:m1")
        #expect(env.send.copy == "Sent to Marginalia.")
        #expect(env.send.marginalia?.article_id == "art_42")
        #expect(env.send.marginalia?.read_url == "https://reader.example.com/read/art_42")
    }

    @Test func sharedComposeStageLoadAndCleanup() throws {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("mxr-shared-compose-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let pdfData = Data("%PDF-1.7 test document".utf8)
        let staged = try MXSharedCompose.stage(
            subject: "Shared invoice",
            body: "https://example.com/invoice",
            files: [
                MXSharedCompose.InputFile(filename: "../invoice.pdf", mimeType: "application/pdf", data: pdfData),
                MXSharedCompose.InputFile(filename: "empty.txt", mimeType: "text/plain", data: Data())
            ],
            baseOverride: root
        )

        #expect(staged.attachments.count == 1)
        #expect(staged.attachments[0].filename == "invoice.pdf")
        #expect(staged.warnings.count == 1)

        let loaded = MXSharedCompose.load(id: staged.id, baseOverride: root)
        #expect(loaded != nil)
        #expect(loaded?.subject == "Shared invoice")
        #expect(loaded?.body == "https://example.com/invoice")
        #expect(loaded?.attachments.count == 1)
        #expect(loaded?.attachments[0].name == "invoice.pdf")
        #expect(loaded?.attachments[0].mimeType == "application/pdf")
        #expect(loaded?.attachments[0].data == pdfData)

        #expect(MXSharedCompose.load(id: "../escape", baseOverride: root) == nil)

        MXSharedCompose.cleanup(id: staged.id, baseOverride: root)
        #expect(MXSharedCompose.load(id: staged.id, baseOverride: root) == nil)
    }

    @Test func todoDueLabelHidesNoDateAndPreservesScheduleText() {
        let undated = MxrTodoItem(
            id: "t1",
            account_id: "acc1",
            title: "Review the TestFlight Terms of Service update",
            when_label: "no date",
            overdue: false
        )
        let undatedResult = ModeTodoDue.label(undated)
        #expect(undatedResult.text.isEmpty)

        let scheduled = MxrTodoItem(
            id: "t2",
            account_id: "acc1",
            title: "Reply to Pombili about the budget",
            when_label: "shows up Sat 16 Jan · act by Mon 18 Jan",
            overdue: false
        )
        let scheduledResult = ModeTodoDue.label(scheduled)
        #expect(scheduledResult.text == "shows up Sat 16 Jan · act by Mon 18 Jan")

        let overdue = MxrTodoItem(
            id: "t3",
            account_id: "acc1",
            title: "Review AppleCare renewal",
            when_label: "estimated renewal Tue 15 Dec",
            overdue: true
        )
        let overdueResult = ModeTodoDue.label(overdue)
        #expect(overdueResult.text == "estimated renewal Tue 15 Dec")
        #expect(overdueResult.tone == .danger)
    }

    @Test func whyHereLineStripsDuplicatePrefixesCaseInsensitively() {
        #expect(MXWhyHereLine.displayReason("Here because: delivery update.") == "Delivery update.")
        #expect(MXWhyHereLine.displayReason("Pat asked you to confirm") == "Pat asked you to confirm")
        #expect(MXWhyHereLine.displayReason("  ") == "")
        #expect(
            MXWhyHereLine.cleanReason("here because: sent by a work tool (rule).")
                == "sent by a work tool (rule)."
        )
        #expect(
            MXWhyHereLine.cleanReason("Here because here because: sent by a work tool (rule).")
                == "sent by a work tool (rule)."
        )
        #expect(
            MXWhyHereLine.cleanReason("sent by a work tool (rule).")
                == "sent by a work tool (rule)."
        )
    }

    @MainActor
    @Test func appStoreOptimisticallyPrunesAndMarksUpdatesRead() {
        let store = AppStore()
        let line = MxrUpdateLine(
            id: "u1",
            section: "needs_a_look",
            account_id: "acc1",
            source_key: "gitlab.com",
            source_name: "GitLab",
            fact: "Failed pipeline",
            count: 2,
            message_ids: ["m1", "m2"],
            thread_ids: ["th1", "th2"],
            latest_message_id: "m1",
            latest_thread_id: "th1",
            unread: true
        )
        store.updatesData = MxrUpdatesDigestData(
            message_count: 2,
            source_count: 1,
            needs_a_look: [line]
        )

        store.setUpdateLineUnreadOptimistically(lineID: "u1", unread: false)
        #expect(store.updatesData?.needs_a_look.first?.unread == false)

        store.pruneUpdatesOptimistically(threadID: "th1", messageIDs: ["m1"])
        #expect(store.updatesData?.needs_a_look.count == 1)
        #expect(store.updatesData?.needs_a_look.first?.count == 1)
        #expect(store.updatesData?.needs_a_look.first?.thread_ids == ["th2"])
        #expect(store.updatesData?.message_count == 1)

        store.pruneUpdatesOptimistically(threadID: "th2", messageIDs: ["m2"])
        #expect(store.updatesData?.needs_a_look.isEmpty == true)
        #expect(store.updatesData?.message_count == 0)
        #expect(store.updatesData?.source_count == 0)
    }

    @Test func buildURLEncodesReadingItemKeyOnceWithoutDoubleEncoding() throws {
        let base = try #require(URL(string: "https://mxr.justlivin.life"))
        let url = try MxrAPIClient.buildURL(
            base: base,
            pathSegments: ["api", "v1", "mail", "reading", "items", "24ebe26b-f61b-5188-8593-428ef8c901f6:0"]
        )
        #expect(
            url.absoluteString
                == "https://mxr.justlivin.life/api/v1/mail/reading/items/24ebe26b-f61b-5188-8593-428ef8c901f6%3A0"
        )
        #expect(!url.absoluteString.contains("%253A"))

        let subpathBase = try #require(URL(string: "https://mxr.justlivin.life/subpath/"))
        let subpathURL = try MxrAPIClient.buildURL(
            base: subpathBase,
            pathSegments: ["api", "v1", "mail", "reading", "items", "a/b:0"]
        )
        #expect(
            subpathURL.absoluteString
                == "https://mxr.justlivin.life/subpath/api/v1/mail/reading/items/a%2Fb%3A0"
        )
    }

    @Test func readingItemEnvelopeDecodesLiveShape() throws {
        let json = """
        {
          "item": {
            "item": {
              "item_key": "24ebe26b-f61b-5188-8593-428ef8c901f6:0",
              "account_id": "073db41d-233a-521a-933b-f8cd8add9cd1",
              "message_id": "24ebe26b-f61b-5188-8593-428ef8c901f6",
              "thread_id": "24ebe26b-f61b-5188-8593-428ef8c901f6",
              "kind": "issue",
              "shape": "digest",
              "title": "3-2-1: On living a beautiful life",
              "standfirst": "Here are 3 ideas...",
              "source": "James Clear",
              "sender_email": "james@jamesclear.com",
              "words": 476,
              "minutes": 1,
              "arrived_at": "2026-12-17T20:47:24Z",
              "why": "Here because: has List-Unsubscribe (rule).",
              "fades": "Fades Thu 31 Dec unless you keep it.",
              "on_later": false,
              "progress": 0.0,
              "opened": false,
              "finished": false
            },
            "paragraphs": [
              {"kind": "heading", "text": "3 Ideas"},
              {"kind": "text", "text": "Happy 3-2-1 Thursday!"}
            ],
            "html": "<p>Happy 3-2-1 Thursday!</p>",
            "minutes_left": 1,
            "pace_wpm": 600
          }
        }
        """
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        let decoded = try decoder.decode(MxrReadingItemEnvelope.self, from: Data(json.utf8))
        #expect(decoded.item.item.item_key == "24ebe26b-f61b-5188-8593-428ef8c901f6:0")
        #expect(decoded.item.paragraphs.count == 2)
        #expect(decoded.item.paragraphs.first?.kind == "heading")
        #expect(decoded.item.minutes_left == 1)
    }

    @Test func todoDetailFormatDecodesEntitiesAndSimplifiesDatesAndLabels() throws {
        #expect(
            TodoDetailFormat.decodeHTMLEntities("Rayner&#39;s lane &amp; &quot;notes&quot; &#x27;ok&#x27;")
                == "Rayner's lane & \"notes\" 'ok'"
        )
        #expect(TodoDetailFormat.decodeHTMLEntities("&amp;lt;tag&amp;gt;") == "&lt;tag&gt;")
        #expect(TodoDetailFormat.fieldLabel("act_by_at") == "Act by")
        #expect(TodoDetailFormat.fieldLabel("surface_at") == "Shows up")
        #expect(TodoDetailFormat.fieldLabel("due_at") == "Due")
        #expect(TodoDetailFormat.fieldLabel("title") == "What")

        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
        let locale = Locale(identifier: "en_GB")
        let noonDate = try #require(MXDate.parseISO8601("2026-12-15T12:00:00Z"))
        let nowDate = try #require(MXDate.parseISO8601("2026-12-18T09:30:00Z"))
        let formattedNoon = TodoDetailFormat.formatDate(noonDate, now: nowDate, calendar: cal, locale: locale)
        #expect(!formattedNoon.contains("12:00"))
        #expect(!formattedNoon.contains("GMT"))
        #expect(formattedNoon.contains("15"))

        let afternoonDate = try #require(MXDate.parseISO8601("2026-12-15T15:30:00Z"))
        let formattedAfternoon = TodoDetailFormat.formatDate(afternoonDate, now: nowDate, calendar: cal, locale: locale)
        #expect(formattedAfternoon.contains("30"))

        let explicitNoon = TodoDetailFormat.formatDate(noonDate, now: nowDate, calendar: cal, locale: locale, omitDateOnlySentinel: false)
        #expect(explicitNoon.contains("12:00"))
    }
}

private final class BundleFinder {}
