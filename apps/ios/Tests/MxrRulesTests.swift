import Foundation
import Testing
@testable import Mxr

struct MxrRulesTests {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try MxrJSON.makeDecoder().decode(type, from: Data(json.utf8))
    }

    @Test func decodesRulesListIncludingRulesWithoutFormFields() throws {
        let env = try decode(MxrRulesEnvelope.self, """
        {"rules":[
          {"id":"r1","account_id":null,"name":"Archive news","enabled":true,"priority":10,
           "conditions":{"type":"field"},"actions":[{"type":"archive"}],
           "created_at":"2026-12-01T10:00:00Z","updated_at":"2026-12-01T10:00:00Z",
           "condition":"from:news@example.com","action":"archive"},
          {"id":"r2","account_id":"acc-1","name":"Snooze rule","enabled":false,"priority":5,
           "conditions":{},"actions":[{"type":"snooze"}],
           "created_at":"2026-12-01T10:00:00Z","updated_at":"2026-12-01T10:00:00Z"}
        ]}
        """)
        #expect(env.rules.count == 2)
        #expect(env.rules[0].form?.condition == "from:news@example.com")
        #expect(env.rules[1].enabled == false)
        #expect(env.rules[1].account_id == "acc-1")
        #expect(env.rules[1].form == nil)
    }

    @Test func decodesRunCountsAndSaysWhenARuleLastRan() throws {
        let env = try decode(MxrRulesEnvelope.self, """
        {"rules":[
          {"id":"r1","name":"Receipts","enabled":true,"priority":10,"condition":"from:a","action":"archive",
           "last_fired_at":"2026-12-17T09:59:30.123456789+00:00","fire_count":14},
          {"id":"r2","name":"Idle","enabled":true,"priority":20,"condition":"from:b","action":"spam",
           "last_fired_at":null,"fire_count":0},
          {"id":"r3","name":"Older server","enabled":true,"priority":30,"condition":"from:c","action":"star"}
        ]}
        """)
        let now = try #require(MxrJSON.parseDate("2026-12-17T12:00:00Z"))
        #expect(env.rules[0].fire_count == 14)
        #expect(env.rules[0].runSummary(now: now) == "Ran 2h ago · 14 matches")
        #expect(env.rules[1].runSummary(now: now) == "Never ran")
        #expect(env.rules[2].fire_count == 0)
        #expect(env.rules[2].runSummary(now: now) == "Never ran")
        let once = MxrRuleSummary(id: "r4", name: "Once", condition: "from:d", action: "trash", last_fired_at: "2026-12-14T12:00:00Z", fire_count: 1)
        #expect(once.runSummary(now: now) == "Ran 3d ago · 1 match")
    }

    @Test func editorOffersSpamAndMovePresets() {
        #expect(RuleEditorRules.actionPresets.contains("spam"))
        #expect(RuleEditorRules.actionPresets.contains("move:Archive"))
        #expect(MxrRuleActions.describe("spam") == "Mark as spam")
        #expect(MxrRuleActions.describe("move:Archive") == "Move to Archive")
    }

    @Test func formEncodingSendsExplicitNulls() throws {
        let form = MxrRuleForm(name: "News", condition: "from:a", action: "archive")
        let data = try JSONEncoder().encode(form)
        let object = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
        #expect(object["id"] is NSNull)
        #expect(object["account_id"] is NSNull)
        #expect(object["priority"] as? Int == 100)
        #expect(object["enabled"] as? Bool == true)
    }

    @Test func decodesHistoryDryRunAndPreviews() throws {
        let history = try decode(MxrRuleHistoryEnvelope.self, """
        {"entries":[{"rule_id":"r1","rule_name":"News","message_id":"m-123456789","actions_applied":["archive"],
          "timestamp":"2026-12-16T08:00:00+00:00","success":false,"error":"provider refused"}]}
        """)
        #expect(history.entries.first?.success == false)
        #expect(history.entries.first?.date != nil)

        let dryRun = try decode(MxrRuleDryRunEnvelope.self, """
        {"results":[{"rule_id":"r1","rule_name":"News","matches":[
          {"message_id":"m1","from":"a@example.com","subject":"Hi","actions":[{"type":"archive"}]},
          {"message_id":"m1","from":"a@example.com","subject":"Hi","actions":[]}]}]}
        """)
        let dryPreview = MxrRulePreview(dryRun: dryRun)
        #expect(dryPreview.matches.count == 2)
        #expect(dryPreview.messageIDs == ["m1"])

        let treatment = try decode(MxrRuleTreatmentPreview.self, """
        {"token":"tok","applied":false,"rule_id":null,"result":{"matches":[
          {"message_id":"m2","from":"b@example.com","subject":"Weekly","before":"Messages","after":"Reading",
           "reason":"matched","winner":"r1","treatment":"reading","blocked":true}],
          "complete":false,"scan_limit":500,"unavailable":0,"notice":"Apply changes only sorting."}}
        """)
        let sorting = MxrRulePreview(treatment: treatment)
        #expect(sorting.token == "tok")
        #expect(sorting.scanLimit == 500)
        #expect(sorting.matches.first?.blocked == true)

        let categories = try decode(MxrRuleCategoriesPreview.self, """
        {"applied":false,"token":"ct","rule_id":"r9","delete":true,"matches":[
          {"message_id":"m3","account_id":"acc","from":"c@example.com","subject":"Bill","category_id":"cat-1",
           "category_name":"Bills","before":true,"after":false,"manual_decision":null,"winner":null,"reason":"rule removed"}],
          "accounts":["acc"],"complete":true,"unavailable":0,"notice":"n"}
        """)
        let categoryPreview = MxrRulePreview(categories: categories)
        #expect(categoryPreview.ruleID == "r9")
        #expect(categoryPreview.matches.first?.before == "Assigned")
        #expect(categoryPreview.matches.first?.after == "Unassigned")
        #expect(categoryPreview.matches.first?.blocked == false)
    }

    @Test func parsesActionListsLikeTheServer() {
        #expect(MxrRuleActions.trimmedParts("mark-read, archive;star") == ["mark-read", "archive", "star"])
        #expect(MxrRuleActions.trimmedParts(#"["label:A,B","archive"]"#) == ["label:A,B", "archive"])
        #expect(MxrRuleActions.parts("[not json") == nil)
        #expect(MxrRuleActions.hasCategoryActions("archive,add-category:c1"))
        #expect(!MxrRuleActions.hasCategoryActions("archive"))
        #expect(MxrRuleActions.hasSortingTreatment("Treatment:reading"))
    }

    @Test func choosesCategoryActionWithoutDuplicates() {
        #expect(MxrRuleActions.chooseCategoryAction("archive", categoryID: "c1") == "archive,add-category:c1")
        #expect(MxrRuleActions.chooseCategoryAction("remove-category:c1,star", categoryID: "c1") == "add-category:c1,star")
        #expect(MxrRuleActions.chooseCategoryAction("", categoryID: "c1") == "add-category:c1")
        #expect(MxrRuleActions.chooseCategoryAction(#"["label:a,b"]"#, categoryID: "c1") == #"["label:a,b","add-category:c1"]"#)
    }

    @Test func mapsOnlyMailActionsTheAppCanApply() {
        #expect(MxrRuleActions.mailActions("mark-read,archive") == [.read, .archive])
        #expect(MxrRuleActions.mailActions("label:Receipts,unlabel:Inbox,move:Archive") == [.labelAdd("Receipts"), .labelRemove("Inbox"), .move("Archive")])
        #expect(MxrRuleActions.mailActions("archive,treatment:reading") == nil)
        #expect(MxrRuleActions.mailActions("label:") == nil)
        #expect(MxrRuleActions.mailActions("") == nil)
    }

    @Test func describesActionsInPlainEnglish() {
        let categories = [MxrPersonalCategory(id: "c1", name: "Bills")]
        #expect(MxrRuleActions.describe("mark-read,archive") == "Mark read, archive")
        #expect(MxrRuleActions.describe("treatment:messages") == "Sort into People")
        #expect(MxrRuleActions.describe("add-category:c1", categories: categories) == "Add to Bills")
        #expect(MxrRuleActions.describe("shell:echo hi") == "Run a shell hook")
        #expect(MxrRuleActions.describe("  ") == "Does nothing yet")
    }

    @Test func previewPlanFollowsTheWebEditor() {
        let saved = MxrRuleForm(id: "r1", name: "News", condition: "from:a", action: "archive")
        #expect(RulePreviewPlan.make(form: MxrRuleForm(), saved: nil, savedKey: nil, deleting: false) == .empty)
        #expect(RulePreviewPlan.make(form: saved, saved: saved, savedKey: "r1", deleting: false) == .dryRun(rule: "r1"))

        var edited = saved
        edited.condition = "from:b"
        edited.account_id = "acc"
        #expect(RulePreviewPlan.make(form: edited, saved: saved, savedKey: "r1", deleting: false) == .search(condition: "from:b", accountID: "acc"))

        var sorting = MxrRuleForm(name: "Sort", condition: "from:a", action: "treatment:reading")
        #expect(RulePreviewPlan.make(form: sorting, saved: nil, savedKey: nil, deleting: false) == .needsSortingDetails)
        sorting.account_id = "acc"
        #expect(RulePreviewPlan.make(form: sorting, saved: nil, savedKey: nil, deleting: false) == .sorting(sorting))

        let category = MxrRuleForm(name: "Bills", condition: "from:a", action: "add-category:c1")
        #expect(RulePreviewPlan.make(form: category, saved: nil, savedKey: nil, deleting: true) == .categories(category, deleting: true))

        var droppedCategory = category
        droppedCategory.action = "archive"
        #expect(RulePreviewPlan.make(form: droppedCategory, saved: category, savedKey: "r2", deleting: false) == .categories(droppedCategory, deleting: false))
    }

    @Test func previewPlanSearchesTheNewAccountWhenOnlyTheAccountChanged() {
        let saved = MxrRuleForm(account_id: "work", id: "r1", name: "News", condition: "from:a", action: "archive")
        var moved = saved
        moved.account_id = "home"
        #expect(RulePreviewPlan.make(form: moved, saved: saved, savedKey: "r1", deleting: false) == .search(condition: "from:a", accountID: "home"))
        moved.account_id = nil
        #expect(RulePreviewPlan.make(form: moved, saved: saved, savedKey: "r1", deleting: false) == .search(condition: "from:a", accountID: nil))
        var renamed = saved
        renamed.name = "Newsletters"
        renamed.action = "trash"
        #expect(RulePreviewPlan.make(form: renamed, saved: saved, savedKey: "r1", deleting: false) == .dryRun(rule: "r1"))
    }

    @Test func validatesFieldsAndRoutesServerErrors() {
        let errors = RuleEditorRules.fieldErrors(form: MxrRuleForm(action: "treatment:reading"), saved: nil)
        #expect(errors[.name] != nil)
        #expect(errors[.condition] != nil)
        #expect(errors[.action] == nil)
        #expect(errors[.account] != nil)

        #expect(RuleEditorRules.field(forServerError: "Unsupported action: spam") == .action)
        #expect(RuleEditorRules.field(forServerError: "Rule name is required") == .name)
        #expect(RuleEditorRules.field(forServerError: "Sorting rules require an account") == .account)
        #expect(RuleEditorRules.field(forServerError: "Sorting condition group cannot be empty") == .condition)
        #expect(RuleEditorRules.field(forServerError: "Preview expired; preview again") == nil)
    }
}
