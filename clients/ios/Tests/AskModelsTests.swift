import Foundation
import Testing
@testable import Mxr

struct AskModelsTests {
    private let conversationJSON = """
    {"kind":"AssistantConversation","conversation":{
      "id":"c0a8012e-0000-4000-8000-000000000001",
      "title":"Newsletters I never open",
      "status":"awaiting_user",
      "created_at":1765900000,
      "updated_at":1765900060,
      "auto_approve":false,
      "items":[
        {"kind":"summary","seq":1,"text":"Earlier we looked at receipts.","created_at":1765900001},
        {"kind":"user","seq":2,"text":"Find newsletters I never open","created_at":1765900002},
        {"kind":"tool_call","seq":3,"call_id":"call-1","tool":"mxr_search","reason":"Looking for newsletters",
         "arguments":{"query":"list:*","limit":20},"state":"done",
         "result":"{\\"count\\":2}",
         "readout":{"total":12,"rows":[{"title":"Weekly digest","sender":"Digest","snippet":"This week","at":1765800000,
           "link":{"kind":"thread","thread_id":"t-1"},"unread":true}],"facts":[{"label":"Senders","value":"4"}]},
         "title":{"running":"Searching your mail","done":"Searched your mail"},"created_at":1765900003},
        {"kind":"tool_call","seq":4,"call_id":"call-2","tool":"mxr_mutate","reason":"Archive them",
         "arguments":{"action":"archive","message_ids":["m-1","m-2"]},"state":"auto_approved",
         "result":"{\\"mutation_id\\":\\"mut-77\\",\\"succeeded\\":2}","created_at":1765900004},
        {"kind":"assistant","seq":5,"text":"You never open [Weekly digest](mxr:thread/t-1). Ask [Sam](mxr:person/p-9).",
         "model":"local","leaves_machine":false,"failed_call_ids":["call-1"],
         "rows":[{"title":"Weekly digest","link":{"kind":"thread","thread_id":"t-1"}},
                 {"title":"Sam","detail":"sam@example.com","link":{"kind":"person","person_id":"p-9"}}],
         "created_at":1765900005}
      ],
      "pending":[
        {"kind":"approval","call_id":"call-3","tool":"mxr_mutate","arguments":{"action":"trash","message_ids":["m-3"]},
         "reason":"These are old","title":"Trash 6 emails",
         "preview":{"result":{"messages":[
           {"id":"m-3","subject":"Sale ends","from":{"name":"Shop","email":"shop@example.com"},"date":"2026-12-01T10:00:00Z"},
           {"id":"m-4","subject":"Last chance","sender":"deals@example.com"}
         ]}}},
        {"kind":"question","call_id":"call-4","reason":"Which ones?","questions":[
          {"question":"Keep which?","header":"Pick","options":[{"label":"None"},{"label":"Digest (recommended)","description":"You read it sometimes"}],
           "multi_select":false,"allow_other":true}
        ]}
      ]
    }}
    """

    private func decodeConversation() throws -> MxrAskConversation {
        try MxrJSON.makeDecoder().decode(MxrAskConversationEnvelope.self, from: Data(conversationJSON.utf8)).conversation
    }

    @Test func decodesConversationWithEveryItemKind() throws {
        let conversation = try decodeConversation()
        #expect(conversation.status == "awaiting_user")
        #expect(conversation.items.map(\.kind) == ["summary", "user", "tool_call", "tool_call", "assistant"])
        #expect(conversation.created_at == 1_765_900_000)
        let search = conversation.items[2]
        #expect(search.stepTitle == "Searched your mail")
        #expect(search.readout?.total == 12)
        #expect(search.readout?.rows.first?.link?.target == .thread("t-1"))
        #expect(search.readout?.facts.first?.value == "4")
        let answer = conversation.items[4]
        #expect(answer.rows.count == 2)
        #expect(answer.rows[1].link?.target == .person("p-9"))
        #expect(answer.failed_call_ids == ["call-1"])
        #expect(conversation.stepTitle(forCallID: "call-1") == "Searched your mail")
    }

    @Test func approvalAndQuestionPendingDecode() throws {
        let conversation = try decodeConversation()
        #expect(conversation.activePending.count == 2)
        let approval = conversation.pending[0]
        #expect(approval.isApproval)
        #expect(approval.displayTitle == "Trash 6 emails")
        #expect(approval.displayWarning == "Can't be undone.")
        guard case .messages(let messages) = MxrAskText.previewSummary(preview: approval.preview, previewError: nil) else {
            Issue.record("Expected a message list preview")
            return
        }
        #expect(messages.map(\.subject) == ["Sale ends", "Last chance"])
        #expect(messages.map(\.from) == ["Shop", "deals@example.com"])
        let question = conversation.pending[1]
        #expect(question.isQuestion)
        #expect(question.questions.first?.allow_other == true)
        let ordered = MxrAskText.orderedOptions(question.questions[0].options)
        #expect(ordered.first?.label == "Digest")
        #expect(ordered.first?.recommended == true)
        #expect(ordered.last?.label == "None")
    }

    @Test func pendingIsIgnoredUnlessAwaitingUser() throws {
        let json = """
        {"id":"c1","title":"x","status":"idle","created_at":1,"updated_at":2,"items":[],
         "pending":[{"kind":"approval","call_id":"a","reason":"r"}],"last_outcome":"step_limit"}
        """
        let conversation = try MxrJSON.makeDecoder().decode(MxrAskConversation.self, from: Data(json.utf8))
        #expect(conversation.activePending.isEmpty)
        #expect(conversation.auto_approve == false)
        #expect(conversation.outcomeNotice?.kind == .stepLimit)
    }

    @Test func undoMutationIDOnlyForAppliedSteps() throws {
        let conversation = try decodeConversation()
        #expect(conversation.items[3].undoMutationID == "mut-77")
        #expect(conversation.items[2].undoMutationID == nil)
        #expect(MxrAskText.mutationID(in: "{\"mutation_id\": \"abc-1\"}") == "abc-1")
        #expect(MxrAskText.mutationID(in: "{\"ok\":true}") == nil)
        #expect(MxrAskText.mutationID(in: nil) == nil)
    }

    @Test func linkTargetsParseMxrScheme() throws {
        #expect(MxrAskText.linkTarget(try #require(URL(string: "mxr:thread/t-1"))) == .thread("t-1"))
        #expect(MxrAskText.linkTarget(try #require(URL(string: "mxr:person/p-9"))) == .person("p-9"))
        #expect(MxrAskText.linkTarget(try #require(URL(string: "mxr://thread/abc"))) == .thread("abc"))
        #expect(MxrAskText.linkTarget(try #require(URL(string: "mxr:label/x"))) == nil)
        #expect(MxrAskText.linkTarget(try #require(URL(string: "https://example.com"))) == nil)
    }

    @Test func markdownKeepsMxrAndWebLinksAndDropsMailto() {
        let rendered = MxrAskText.markdown("See [it](mxr:thread/t-1), [site](https://example.com) and [mail](mailto:a@b.c).")
        let links = rendered.runs.compactMap(\.link).map(\.absoluteString)
        #expect(links == ["mxr:thread/t-1", "https://example.com"])
        #expect(String(rendered.characters) == "See it, site and mail.")
    }

    @Test func transcriptGroupsStepsAndAnsweredQuestions() throws {
        let conversation = try decodeConversation()
        let blocks = AskTranscript.blocks(for: conversation)
        #expect(blocks.count == 4)
        if case .steps(let steps) = blocks[2].kind {
            #expect(steps.count == 2)
            #expect(AskTranscript.foldLine(steps) == "2 steps · 12 found · 1 change made")
        } else {
            Issue.record("Expected the two tool calls to fold into one steps block")
        }

        let answered = """
        {"id":"c2","title":"","status":"idle","created_at":1,"updated_at":1,"pending":[],"items":[
          {"kind":"tool_call","seq":1,"call_id":"q","tool":"ask_user","reason":"Which?","arguments":{},"state":"answered",
           "result":"{\\"answers\\":[{\\"selected\\":[\\"Digest\\"],\\"other\\":\\"and Sam\\"}]}","created_at":1}
        ]}
        """
        let second = try MxrJSON.makeDecoder().decode(MxrAskConversation.self, from: Data(answered.utf8))
        let secondBlocks = AskTranscript.blocks(for: second)
        guard case .user(let text) = secondBlocks.first?.kind else {
            Issue.record("Expected an answered question to show as a user bubble")
            return
        }
        #expect(text == "Digest, and Sam")
    }

    @Test func draftPreviewAndFailurePreview() throws {
        let draftJSON = """
        {"draft":{"to":[{"email":"sam@example.com"},{"email":"kim@example.com"}],"subject":"Hello","body_markdown":"Hi there"}}
        """
        let preview = try JSONDecoder().decode(MxrAskJSON.self, from: Data(draftJSON.utf8))
        guard case .draft(let draft) = MxrAskText.previewSummary(preview: preview, previewError: nil) else {
            Issue.record("Expected a draft preview")
            return
        }
        #expect(draft.to == "sam@example.com, kim@example.com")
        #expect(draft.subject == "Hello")
        #expect(draft.body == "Hi there")
        #expect(MxrAskText.previewSummary(preview: nil, previewError: "boom") == .failed("boom"))
        #expect(MxrAskText.previewSummary(preview: nil, previewError: nil) == .empty)
    }

    @Test func warningsFollowTheIrreversibleToolList() {
        #expect(MxrAskText.irreversibleWarning(tool: "mxr_send_draft", arguments: nil) == "Sends an email. Can't be undone.")
        #expect(MxrAskText.irreversibleWarning(tool: "mxr_delete_draft", arguments: nil) == "Can't be undone.")
        #expect(MxrAskText.irreversibleWarning(tool: "mxr_mutate", arguments: .object(["action": .string("archive")])) == nil)
        #expect(MxrAskText.irreversibleWarning(tool: "mxr_mutate", arguments: .object(["action": .string("spam")])) == "Can't be undone.")
        #expect(MxrAskText.toolWords("mxr_list_senders") == "List senders")
    }

    @Test func decisionsEncodeTheDaemonShape() throws {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        let approve = String(decoding: try encoder.encode(MxrAskDecision.approve(callID: "c1")), as: UTF8.self)
        #expect(approve == "{\"call_id\":\"c1\",\"decision\":\"approve\"}")
        let reject = String(decoding: try encoder.encode(MxrAskDecision.reject(callID: "c1", reason: "not these")), as: UTF8.self)
        #expect(reject == "{\"call_id\":\"c1\",\"decision\":\"reject\",\"reason\":\"not these\"}")
        let skip = String(decoding: try encoder.encode(MxrAskDecision.reject(callID: "c1", reason: nil)), as: UTF8.self)
        #expect(skip == "{\"call_id\":\"c1\",\"decision\":\"reject\"}")
        let answer = String(
            decoding: try encoder.encode(MxrAskDecision.answer(callID: "c1", answers: [MxrAskAnswer(selected: ["A"], other: "x")])),
            as: UTF8.self
        )
        #expect(answer == "{\"answers\":[{\"other\":\"x\",\"selected\":[\"A\"]}],\"call_id\":\"c1\",\"decision\":\"answer\"}")
    }

    @Test func summariesAndAvailabilityDecode() throws {
        let list = """
        {"kind":"AssistantConversations","conversations":[
          {"id":"a","title":"One","status":"idle","created_at":1,"updated_at":2,"message_count":4,"pending_count":0},
          {"id":"b","title":"Two","status":"awaiting_user","created_at":1,"updated_at":2,"message_count":2,"pending_count":1},
          {"id":"c","title":"Three","status":"running","created_at":1,"updated_at":2,"message_count":1,"pending_count":0}
        ]}
        """
        let summaries = try MxrJSON.makeDecoder().decode(MxrAskConversationsEnvelope.self, from: Data(list.utf8)).conversations
        #expect(summaries.map(\.statusLine) == ["4 messages", "Waiting for you", "Working"])
        let availability = """
        {"kind":"AssistantAvailability","availability":{"available":false,"leaves_machine":false,"reason":"No key set."}}
        """
        let decoded = try MxrJSON.makeDecoder().decode(MxrAskAvailabilityEnvelope.self, from: Data(availability.utf8)).availability
        #expect(decoded.available == false)
        #expect(decoded.reason == "No key set.")
        let delete = """
        {"kind":"AssistantDelete","delete":{"conversation_id":"a","title":"One","message_count":4,"dry_run":true,"deleted":false}}
        """
        let proof = try MxrJSON.makeDecoder().decode(MxrAskDeleteEnvelope.self, from: Data(delete.utf8)).delete
        #expect(proof.dry_run)
        #expect(proof.message_count == 4)
    }
}
