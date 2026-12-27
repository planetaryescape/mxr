import Foundation
import Testing
@testable import Mxr

struct AskLiveTests {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try MxrJSON.makeDecoder().decode(type, from: Data(json.utf8))
    }

    @Test func decodesAssistantUpdatedEventsFromTheStream() throws {
        let writing = try decode(MxrDaemonEvent.self, """
        {"event":"AssistantUpdated","conversation_id":"asst_1","status":"running","progress":{"kind":"writing","text":"You have **two**"}}
        """)
        #expect(writing.assistant == MxrAskLiveEvent(conversation_id: "asst_1", status: "running", progress: .writing(text: "You have **two**")))

        let calling = try decode(MxrDaemonEvent.self, """
        {"event":"AssistantUpdated","conversation_id":"asst_1","status":"running","progress":{"kind":"calling","tool":"mxr_search","reason":"Find it","title":"Searching your mail"}}
        """)
        #expect(calling.assistant?.progress?.liveLine == "Searching your mail")

        let settled = try decode(MxrDaemonEvent.self, """
        {"event":"AssistantUpdated","conversation_id":"asst_1","status":"idle"}
        """)
        #expect(settled.assistant?.isRunning == false)
        #expect(settled.assistant?.progress == nil)

        let other = try decode(MxrDaemonEvent.self, """
        {"event":"NewMessages","account_id":"a1","conversation_id":"asst_1"}
        """)
        #expect(other.assistant == nil)
    }

    @Test func liveStateKeepsWritingUntilAToolStartsAndRefetchesOnlyForStructuralEvents() {
        let start = Date(timeIntervalSince1970: 1_000)
        let thinking = MxrAskLiveEvent(conversation_id: "c", status: "running", progress: .thinking(step: 1))
        let writing = MxrAskLiveEvent(conversation_id: "c", status: "running", progress: .writing(text: "Partial"))
        let calling = MxrAskLiveEvent(conversation_id: "c", status: "running", progress: .calling(tool: "mxr_count", reason: "", title: nil))
        let bare = MxrAskLiveEvent(conversation_id: "c", status: "running", progress: nil)
        let done = MxrAskLiveEvent(conversation_id: "c", status: "idle", progress: nil)

        var state = MxrAskLiveState().applying(thinking, now: start)
        #expect(state.line == "Reading your request")
        #expect(state.startedAt == start)

        state = state.applying(writing, now: start.addingTimeInterval(5))
        #expect(state.writing == "Partial")
        #expect(state.line == "Writing the answer")
        #expect(state.startedAt == start)

        state = state.applying(bare)
        #expect(state.writing == "Partial")

        state = state.applying(calling)
        #expect(state.writing == nil)
        #expect(state.line == MxrAskText.toolWords("mxr_count"))

        #expect(state.applying(done) == MxrAskLiveState())
        #expect(!MxrAskLiveState.needsRefetch(writing))
        #expect(MxrAskLiveState.needsRefetch(calling))
        #expect(MxrAskLiveState.needsRefetch(done))
        #expect(MxrAskProgress.thinking(step: 3).liveLine == "Deciding what to do next")
        #expect(MxrAskProgress.summarizing.liveLine == "Making room: summarising earlier messages")
    }

    @Test func decodesModelsChangeAndStepRows() throws {
        let models = try decode(MxrAskModelsEnvelope.self, """
        {"kind":"AssistantModels","models":{"current":"claude-haiku","choices":[
          {"id":"claude-haiku","label":"Claude Haiku 5.5","cloud":true,"sees":"conversation","available":true},
          {"id":"local-small","label":"Local small","cloud":false,"sees":"conversation","available":false,"unavailable_reason":"Run mxr llm pull"}
        ]}}
        """).models
        #expect(models.currentChoice?.label == "Claude Haiku 5.5")
        #expect(models.choices[1].available == false)
        #expect(models.choices[1].unavailable_reason == "Run mxr llm pull")
        #expect(models.choices[1].whereLine == "On the computer that runs mxr")

        let change = try decode(MxrAskModelChangeEnvelope.self, """
        {"kind":"AssistantModelChange","change":{"dry_run":false,"changed":true,"previous":"claude-haiku","models":{"current":"local-small","choices":[]}}}
        """)
        #expect(change.change.models.current == "local-small")

        let rows = try decode(MxrAskStepRows.self, """
        {"kind":"AssistantStepRows","rows":[{"title":"A","link":{"kind":"thread","thread_id":"t1"}},{"title":"B"}],"listed":2,"total":9}
        """)
        #expect(rows.rows.count == 2)
        #expect(rows.unloaded == 7)
        let all = try decode(MxrAskStepRows.self, """
        {"rows":[],"listed":0,"total":null}
        """)
        #expect(all.unloaded == 0)
    }

    @Test func citationsSkipLinksAlreadyListedAsRows() {
        let text = "See [Weekly **digest**](mxr:thread/t-1), [Sam](mxr:person/p-9) and [Weekly digest](mxr:thread/t-1). Also [site](https://example.com)."
        let all = MxrAskText.citations(in: text)
        #expect(all.map(\.target) == [.thread("t-1"), .person("p-9")])
        #expect(all.first?.title == "Weekly digest")

        let rows = [MxrAskReadoutRow(title: "Sam", link: MxrAskLink(kind: "person", person_id: "p-9"))]
        #expect(MxrAskText.citations(in: text, excluding: rows).map(\.target) == [.thread("t-1")])
        #expect(MxrAskText.citations(in: "No links here.").isEmpty)
    }

    @Test func decodesThreadPreviews() throws {
        let env = try decode(MxrThreadPreviewsEnvelope.self, """
        {"kind":"ThreadPreviews","previews":[{"thread_id":"t1","subject":"Plan","sender_name":"Ada","sender_email":"ada@example.com",
          "latest_at":1765900000,"message_count":3,"unread_count":1,"snippet":"Draft attached","has_attachments":true}]}
        """)
        let preview = try #require(env.previews.first)
        #expect(preview.senderLine == "Ada <ada@example.com>")
        #expect(preview.latestDate == Date(timeIntervalSince1970: 1_765_900_000))
        #expect(preview.has_attachments)
    }
}

struct DiagnosticsExtrasTests {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try MxrJSON.makeDecoder().decode(type, from: Data(json.utf8))
    }

    @Test func decodesTheSemanticSnapshotFromStatusAndSnapshotShapes() throws {
        let status = try decode(MxrSemanticSnapshotEnvelope.self, """
        {"status":{"enabled":true,"active_profile":"bge-small-en-v1.5","profiles":[
          {"id":"p1","profile":"bge-small-en-v1.5","backend":"fastembed","model_revision":"r1","dimensions":384,"status":"indexing",
           "installed_at":null,"activated_at":null,"last_indexed_at":null,"progress_completed":1200,"progress_total":5000,"last_error":null},
          {"id":"p2","profile":"bge-m3","backend":"fastembed","model_revision":"r1","dimensions":1024,"status":"error",
           "progress_completed":0,"progress_total":5000,"last_error":"Download failed"}
        ],"runtime":{"queue_depth":4,"in_flight":1,"power_saving":"paused"}}}
        """).snapshot
        #expect(status.enabled)
        #expect(status.activeTitle == "English, small")
        #expect(status.activeRecord?.progressLine == "Indexing · 1,200 of 5,000 indexed")
        #expect(status.record(for: .bgeM3)?.last_error == "Download failed")
        #expect(status.record(for: .multilingualSmall) == nil)
        #expect(status.queue_depth == 4)
        #expect(status.in_flight == 1)
        #expect(status.powerSavingLine == "Paused until the computer is plugged in, because its battery is low.")

        let snapshot = try decode(MxrSemanticSnapshotEnvelope.self, """
        {"kind":"SemanticStatus","snapshot":{"enabled":false,"active_profile":"bge-m3","profiles":[]}}
        """).snapshot
        #expect(!snapshot.enabled)
        #expect(snapshot.activeTitle == "Many languages, large")
        #expect(snapshot.queue_depth == 0)
        #expect(snapshot.powerSavingLine == nil)
    }

    @Test func semanticJobsDescribeTheirScopeBeforeTheyRun() {
        let snapshot = MxrSemanticSnapshot(
            enabled: true,
            active_profile: "bge-small-en-v1.5",
            profiles: [
                MxrSemanticProfileRecord(profile: "bge-small-en-v1.5", status: "ready", progress_completed: 4000, progress_total: 5000),
                MxrSemanticProfileRecord(profile: "bge-m3", status: "indexing", progress_completed: 10, progress_total: 5000)
            ]
        )
        #expect(SemanticJob.backfill.message(snapshot).contains("about 1,000 emails"))
        #expect(SemanticJob.reindex.message(snapshot).contains("5,000 emails again"))
        #expect(SemanticJob.use(.bgeM3).message(snapshot).contains("indexing · 10 of 5,000 indexed"))
        #expect(SemanticJob.use(.bgeSmall).message(snapshot) == "Search uses English, small at once.")
        #expect(SemanticJob.install(.multilingualSmall).message(snapshot).contains("multilingual-e5-small"))
        #expect(!SemanticJob.disable.needsConfirmation)
        #expect(SemanticJob.enable.needsConfirmation)
        #expect(SemanticJob.reindex.needsConfirmation)
    }

    @Test func decodesEventCategoriesAndInviteThreads() throws {
        let categories = try decode(MxrEventCategoriesEnvelope.self, """
        {"kind":"EventCategories","categories":["sync","rules"]}
        """)
        #expect(categories.categories == ["sync", "rules"])

        let invites = try decode(MxrInvitesEnvelope.self, """
        {"invites":[
          {"id":"i1","account_id":"a1","message_id":"m1","thread_id":"t1","metadata":{"summary":"Plan"},"created_at":1,"updated_at":2},
          {"id":"i2","account_id":"a1","message_id":"m2","thread_id":null,"metadata":{},"created_at":1,"updated_at":2},
          {"id":"i3","account_id":"a1","message_id":"m3","metadata":{},"created_at":1,"updated_at":2}
        ]}
        """)
        #expect(invites.invites.map(\.thread_id) == ["t1", nil, nil])
    }
}

struct SoundToneTests {
    @Test func everyPickableSoundAndAllDoneHasATone() {
        for sound in MxrChimeSettings.sounds.map(\.value) where sound != "none" {
            #expect(MxrTone.voices[sound] != nil, "No tone for \(sound)")
        }
        #expect(MxrTone.voices[MxrTone.allDone] != nil)
        #expect(MxrTone.samples(for: "none", volume: 1, sampleRate: 44_100).isEmpty)
    }

    @Test func tonesFollowTheVolumeSettingAndStayShort() {
        let rate = 44_100.0
        #expect(MxrTone.samples(for: "pop", volume: 0, sampleRate: rate).isEmpty)
        let full = MxrTone.samples(for: "archive", volume: 1, sampleRate: rate)
        let half = MxrTone.samples(for: "archive", volume: 0.5, sampleRate: rate)
        let fullPeak = full.map { abs($0) }.max() ?? 0
        let halfPeak = half.map { abs($0) }.max() ?? 0
        #expect(fullPeak <= Float(0.9 * MxrTone.masterLevel) + 0.001)
        #expect(fullPeak > Float(0.9 * MxrTone.masterLevel) * 0.8)
        #expect(abs(halfPeak - fullPeak / 2) < 0.01)
        #expect(full.count == Int(((0.14 + MxrTone.tailSeconds) * rate).rounded(.up)))
        #expect(MxrTone.samples(for: "archive", volume: 7, sampleRate: rate) == full)
        for voice in MxrTone.voices.keys {
            let samples = MxrTone.samples(for: voice, volume: 1, sampleRate: rate)
            #expect(Double(samples.count) / rate <= 0.25 + MxrTone.tailSeconds + 0.001)
            #expect(abs(samples.last ?? 1) < 0.001)
        }
    }
}
