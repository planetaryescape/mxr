import XCTest

@MainActor
final class MxrJourneyTests: XCTestCase {
    private var screenshotDir: URL {
        if let envPath = ProcessInfo.processInfo.environment["MXR_SCREENSHOT_DIR"], !envPath.isEmpty {
            let url = URL(fileURLWithPath: envPath, isDirectory: true)
            try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
            return url
        }
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mxr-ios-screenshots", isDirectory: true)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    private func capture(_ name: String) {
        let shot = XCUIScreen.main.screenshot()
        let attachment = XCTAttachment(screenshot: shot)
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
        let fileURL = screenshotDir.appendingPathComponent("\(name).png")
        try? shot.pngRepresentation.write(to: fileURL)
    }

    private func checkpoint(_ name: String, in app: XCUIApplication) {
        capture(name)
        assertStillSignedIn(app, name)
    }

    private func tapWhenSettled(_ element: XCUIElement) {
        var last = element.frame
        for _ in 0..<12 {
            usleep(250_000)
            let now = element.frame
            if now == last { break }
            last = now
        }
        element.tap()
    }

    private func tapBack(in app: XCUIApplication) {
        let back = app.navigationBars.buttons.element(boundBy: 0)
        if back.waitForExistence(timeout: 2) {
            back.tap()
        }
    }

    private func launchSample(theme: String, useSavedLayout: Bool = false) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(en)", "-mxr.themeMode", theme]
        if !useSavedLayout {
            app.launchArguments += ["-mxr.inboxLayout", "<dict/>"]
        }
        app.launchEnvironment["MXR_TEST_SAMPLE_MODE"] = "1"
        app.launch()
        return app
    }

    private func openBox(_ id: String, in app: XCUIApplication) -> Bool {
        let boxes = app.buttons["shell.boxes"]
        guard boxes.waitForExistence(timeout: 5) else { return false }
        boxes.tap()
        let tile = app.buttons["boxes.\(id)"]
        guard tile.waitForExistence(timeout: 5) else { return false }
        tile.tap()
        sleep(1)
        return true
    }

    private func closeSheet(in app: XCUIApplication) {
        for title in ["Close", "Cancel", "Done"] where app.buttons[title].exists {
            app.buttons[title].tap()
            sleep(1)
            return
        }
        app.swipeDown()
        sleep(1)
    }

    func testFullVisualJourneyAndScreenshots() {
        let onboardingApp = XCUIApplication()
        onboardingApp.launchArguments = ["-AppleLanguages", "(en)", "-mxr.themeMode", "midnight"]
        onboardingApp.launchEnvironment["MXR_TEST_RESET_KEYCHAIN"] = "1"
        onboardingApp.launch()
        XCTAssertTrue(onboardingApp.staticTexts["mxr"].waitForExistence(timeout: 10))
        capture("01-onboarding")
        onboardingApp.terminate()

        let app = launchSample(theme: "midnight")

        XCTAssertTrue(app.buttons["shell.boxes"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["shell.search"].exists)
        XCTAssertFalse(app.tabBars.firstMatch.exists)
        sleep(1)
        checkpoint("02-inbox-dark", in: app)
        app.swipeUp()
        sleep(1)
        checkpoint("03-inbox-dark-bundles", in: app)
        app.swipeDown()
        sleep(1)

        let screener = app.buttons["inbox.screener"]
        if screener.waitForExistence(timeout: 3) {
            screener.tap()
            XCTAssertTrue(app.buttons["screener.in"].waitForExistence(timeout: 5))
            sleep(1)
            checkpoint("04-screener", in: app)
            app.buttons["screener.in"].tap()
            sleep(1)
            checkpoint("05-screener-next", in: app)
            tapBack(in: app)
            sleep(1)
        }

        let compose = app.buttons["shell.compose"]
        XCTAssertTrue(compose.waitForExistence(timeout: 3))
        compose.tap()
        sleep(1)
        checkpoint("06-compose", in: app)
        closeSheet(in: app)

        app.buttons["shell.search"].tap()
        sleep(1)
        checkpoint("07-search", in: app)
        let invoices = app.buttons["Invoices this year"]
        XCTAssertTrue(invoices.waitForExistence(timeout: 5))
        tapWhenSettled(invoices)
        let invoice = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Invoice 2847'")).firstMatch
        XCTAssertTrue(invoice.waitForExistence(timeout: 5), "The saved search should find the sample invoice")
        checkpoint("07b-saved-search", in: app)
        closeSheet(in: app)

        app.buttons["shell.boxes"].tap()
        XCTAssertTrue(app.buttons["boxes.people"].waitForExistence(timeout: 5))
        sleep(1)
        checkpoint("08-boxes", in: app)
        closeSheet(in: app)

        XCTAssertTrue(openBox("people", in: app))
        checkpoint("09-people", in: app)
        let patCell = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Pat Colleague'")).firstMatch
        guard patCell.waitForExistence(timeout: 5) else { return XCTFail("Pat should appear in sample mail") }
        patCell.tap()
        let attachment = app.buttons.matching(NSPredicate(format: "label CONTAINS 'schedule-2026.pdf'")).firstMatch
        XCTAssertTrue(attachment.waitForExistence(timeout: 5))
        checkpoint("10-person-page", in: app)
        tapWhenSettled(attachment)
        XCTAssertTrue(app.staticTexts["Sample mail has no real files to open."].waitForExistence(timeout: 5))
        let reply = app.descendants(matching: .any)["mail.replyField"]
        tapWhenSettled(reply)
        let draft = "Thursday works for me. I will book the train this afternoon and send you the times. Thanks for checking about the ticket!"
        reply.typeText(draft)
        let send = app.buttons["mail.replySend"]
        let expand = app.buttons["Open in the full composer"]
        XCTAssertTrue(send.wait(for: \.isHittable, toEqual: true, timeout: 5))
        XCTAssertTrue(expand.isHittable)
        if app.keyboards.firstMatch.exists {
            XCTAssertLessThanOrEqual(send.frame.maxY, app.keyboards.firstMatch.frame.minY)
        }
        checkpoint("10b-inline-reply", in: app)
        expand.tap()
        let message = app.textViews["Message"]
        XCTAssertTrue(message.waitForExistence(timeout: 5))
        XCTAssertTrue((message.value as? String)?.contains(draft) == true)
        checkpoint("10c-expanded-reply", in: app)
        tapWhenSettled(app.buttons["Close"])
        XCTAssertTrue(message.waitForNonExistence(timeout: 5))
        XCTAssertTrue(send.wait(for: \.isHittable, toEqual: true, timeout: 5))
        XCTAssertTrue((reply.value as? String)?.contains(draft) == true)
        checkpoint("10d-resumed-reply", in: app)
        tapWhenSettled(expand)
        XCTAssertTrue(message.waitForExistence(timeout: 5))
        let update = "I can meet you at the station at noon. Let me know which platform to head to."
        message.typeText("\n\n" + update)
        tapWhenSettled(app.buttons["Edit To"])
        let to = app.textFields["compose.recipient.To"]
        XCTAssertTrue(to.waitForExistence(timeout: 5))
        to.typeText("alex@example.com")
        message.tap()
        XCTAssertTrue(app.buttons["Edit To"].waitForExistence(timeout: 5))
        XCTAssertTrue((app.buttons["Edit To"].value as? String)?.contains("alex@example.com") == true)
        tapWhenSettled(app.buttons["Close"])
        XCTAssertTrue(message.waitForNonExistence(timeout: 5))
        XCTAssertTrue(send.wait(for: \.isHittable, toEqual: true, timeout: 5))
        XCTAssertTrue((reply.value as? String)?.contains(draft) == true)
        XCTAssertTrue((reply.value as? String)?.contains(update) == true)
        let done = app.buttons["Done here"].firstMatch
        XCTAssertTrue(done.wait(for: \.isHittable, toEqual: true, timeout: 5))
        XCTAssertLessThanOrEqual(max(send.frame.maxY, expand.frame.maxY), done.frame.minY)
        checkpoint("10e-reopened-reply", in: app)
        tapWhenSettled(expand)
        XCTAssertTrue(message.waitForExistence(timeout: 5))
        XCTAssertTrue((app.buttons["Edit To"].value as? String)?.contains("alex@example.com") == true)
        app.buttons["compose.more"].tap()
        tapWhenSettled(app.buttons["Discard draft"])
        XCTAssertTrue(app.staticTexts["Discard this draft?"].waitForExistence(timeout: 5))
        app.buttons["Discard draft"].tap()
        XCTAssertTrue(message.waitForNonExistence(timeout: 5))
        tapBack(in: app)
        sleep(1)

        XCTAssertTrue(openBox("todo", in: app))
        checkpoint("11-todos", in: app)

        XCTAssertTrue(openBox("reading", in: app))
        checkpoint("12-reading", in: app)
        let issue = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'This Week in Rust' OR label CONTAINS[c] 'SQLite' OR label CONTAINS[c] 'Changelog'")).firstMatch
        if issue.waitForExistence(timeout: 3) {
            issue.tap()
            sleep(1)
            checkpoint("13-newsletter-reader", in: app)
            tapBack(in: app)
            sleep(1)
        }

        XCTAssertTrue(openBox("updates", in: app))
        checkpoint("14-updates", in: app)

        XCTAssertTrue(openBox("archive", in: app))
        checkpoint("15-archive", in: app)

        app.buttons["shell.boxes"].tap()
        let inboxRow = app.buttons["boxes.mailbox.inbox"]
        XCTAssertTrue(reveal(inboxRow, in: app))
        tapWhenSettled(inboxRow)
        sleep(1)
        checkpoint("16-all-inbox", in: app)
        let firstThread = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'inbox.thread.'")).firstMatch
        if firstThread.waitForExistence(timeout: 3) {
            firstThread.tap()
            XCTAssertTrue(app.buttons["reader.reply"].waitForExistence(timeout: 5))
            XCTAssertTrue(app.buttons["reader.done"].exists)
            XCTAssertFalse(app.buttons["shell.boxes"].exists)
            sleep(1)
            checkpoint("17-thread-reader", in: app)
            tapBack(in: app)
            sleep(1)
        }

        app.buttons["shell.boxes"].tap()
        app.swipeUp()
        let settingsRow = app.buttons.matching(NSPredicate(format: "label BEGINSWITH[c] 'Settings'")).firstMatch
        if settingsRow.waitForExistence(timeout: 3) {
            tapWhenSettled(settingsRow)
            sleep(1)
            checkpoint("18-settings", in: app)
        }
        app.terminate()

        for (index, theme) in ["light", "paper", "eclipse"].enumerated() {
            let themed = launchSample(theme: theme)
            XCTAssertTrue(themed.buttons["shell.boxes"].waitForExistence(timeout: 10))
            sleep(1)
            capture("\(19 + index)-inbox-\(theme)")
            themed.terminate()
        }
    }

    private func reveal(_ element: XCUIElement, in app: XCUIApplication) -> Bool {
        guard element.waitForExistence(timeout: 5) else { return false }
        var swipes = 0
        while !element.isHittable && swipes < 8 {
            app.swipeUp()
            swipes += 1
        }
        return element.isHittable
    }

    private func assertStillSignedIn(_ app: XCUIApplication, _ name: String) {
        XCTAssertEqual(app.state, .runningForeground, "\(name) closed the app")
        XCTAssertFalse(app.buttons["connect.sample"].exists, "\(name) signed the phone out")
        XCTAssertFalse(app.buttons["boxes.connectServer.confirm"].exists, "\(name) opened the prompt to leave sample mail")
    }

    func testInboxLayoutSurvivesRelaunch() {
        continueAfterFailure = false
        let app = launchSample(theme: "midnight", useSavedLayout: true)
        let boxes = app.buttons["shell.boxes"]
        let edit = app.buttons["boxes.edit"]
        let inbox = app.buttons["boxes.mailbox.inbox"]
        let people = app.buttons["boxes.people"]
        let modes = app.switches["layout.modes"].firstMatch
        let inboxFirst = app.buttons["layout.inboxFirst"]
        let reset = app.buttons["layout.reset"]
        let back = app.buttons["BackButton"].firstMatch
        let byDate = app.buttons["By date"]
        let byPerson = app.buttons["By person"]
        func toggleModes() {
            let control = modes.switches.firstMatch
            tapWhenSettled(control.exists ? control : modes)
        }
        func resetOrder() {
            if !reset.exists || !reset.isHittable { app.swipeUp() }
            XCTAssertTrue(reset.waitForExistence(timeout: 5))
            tapWhenSettled(reset)
            if !byDate.exists || !byDate.isHittable { app.swipeDown() }
            XCTAssertTrue(inboxFirst.waitForExistence(timeout: 5))
        }

        XCTAssertTrue(boxes.waitForExistence(timeout: 10))
        boxes.tap()
        XCTAssertTrue(edit.waitForExistence(timeout: 5))
        edit.tap()
        XCTAssertTrue(modes.waitForExistence(timeout: 5))
        if !byDate.exists { toggleModes() }
        XCTAssertTrue(byDate.waitForExistence(timeout: 5))
        if !inboxFirst.exists { resetOrder() }
        if !byPerson.isSelected { byPerson.tap() }
        XCTAssertTrue(inboxFirst.waitForExistence(timeout: 5))
        capture("layout-edit")
        tapWhenSettled(inboxFirst)
        XCTAssertTrue(inboxFirst.waitForNonExistence(timeout: 5))
        tapWhenSettled(back)
        XCTAssertTrue(people.waitForExistence(timeout: 5))
        XCTAssertTrue(inbox.waitForExistence(timeout: 5))
        XCTAssertLessThan(inbox.frame.minX, people.frame.minX)
        capture("layout-inbox-first")
        edit.tap()
        XCTAssertTrue(modes.waitForExistence(timeout: 5))
        toggleModes()
        XCTAssertTrue(byDate.waitForNonExistence(timeout: 5))
        capture("layout-modes-off")
        app.terminate()
        app.launch()

        XCTAssertTrue(boxes.waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["All accounts"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["More"].exists)
        XCTAssertFalse(app.buttons["inbox.screener"].exists)
        XCTAssertTrue(app.buttons["shell.compose"].exists)
        XCTAssertTrue(app.buttons["shell.search"].exists)
        let firstStar = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'inbox.star.'")).firstMatch
        let firstThread = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'inbox.thread.'")).firstMatch
        capture("layout-date-inbox")
        XCTAssertTrue(firstStar.waitForExistence(timeout: 5))
        let originalLabel = firstStar.label
        firstStar.tap()
        XCTAssertNotEqual(firstStar.label, originalLabel)
        firstStar.tap()
        XCTAssertEqual(firstStar.label, originalLabel)
        let avatar = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'inbox.select.'")).firstMatch
        XCTAssertGreaterThanOrEqual(avatar.frame.width, 44)
        XCTAssertGreaterThanOrEqual(avatar.frame.height, 44)
        avatar.tap()
        XCTAssertTrue(app.staticTexts["1 selected"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["shell.compose"].exists)
        XCTAssertFalse(firstStar.exists)
        capture("layout-select")
        app.buttons["Done"].tap()
        XCTAssertTrue(firstStar.waitForExistence(timeout: 5))
        firstThread.tap()
        XCTAssertTrue(app.buttons["reader.reply"].waitForExistence(timeout: 5))
        tapWhenSettled(back)
        XCTAssertTrue(firstThread.waitForExistence(timeout: 5))
        boxes.tap()
        XCTAssertTrue(inbox.waitForExistence(timeout: 5))
        XCTAssertFalse(people.exists)
        capture("layout-mailboxes")
        inbox.tap()
        XCTAssertTrue(edit.waitForNonExistence(timeout: 5))
        XCTAssertFalse(back.exists)

        boxes.tap()
        XCTAssertTrue(edit.waitForExistence(timeout: 5))
        edit.tap()
        XCTAssertTrue(modes.waitForExistence(timeout: 5))
        toggleModes()
        XCTAssertTrue(byDate.waitForExistence(timeout: 5))
        XCTAssertTrue(byPerson.isSelected)
        XCTAssertFalse(inboxFirst.exists)
        tapWhenSettled(byDate)
        XCTAssertTrue(byDate.isSelected)
        resetOrder()
        tapWhenSettled(back)
        XCTAssertTrue(people.waitForExistence(timeout: 5))
        closeSheet(in: app)
        XCTAssertTrue(app.buttons["More"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["inbox.screener"].exists)
        boxes.tap()
        XCTAssertTrue(edit.waitForExistence(timeout: 5))
        edit.tap()
        XCTAssertTrue(byPerson.waitForExistence(timeout: 5))
        tapWhenSettled(byPerson)
        tapWhenSettled(back)
        XCTAssertTrue(people.waitForExistence(timeout: 5))
        closeSheet(in: app)
        XCTAssertTrue(app.buttons["inbox.screener"].waitForExistence(timeout: 5))
    }

    func testInboxPreviewPrivacyAndLargeText() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchEnvironment["MXR_TEST_SAMPLE_MODE"] = "1"
        let firstThread = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'inbox.thread.'")).firstMatch
        let firstStar = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'inbox.star.'")).firstMatch
        for (theme, preview, size) in [("light", false, "UICTContentSizeCategoryL"), ("midnight", true, "UICTContentSizeCategoryAccessibilityXL")] {
            app.launchArguments = [
                "-AppleLanguages", "(en)", "-mxr.themeMode", theme,
                "-mxr.inboxLayout", "<dict><key>showsModes</key><false/></dict>",
                "-mxr.showInboxSnippet", preview ? "<true/>" : "<false/>",
                "-UIPreferredContentSizeCategoryName", size
            ]
            app.launch()
            XCTAssertTrue(firstThread.waitForExistence(timeout: 10))
            XCTAssertTrue(firstThread.label.contains("RustConf 2026 invite"))
            XCTAssertEqual(firstThread.label.contains("I asked my manager"), preview)
            XCTAssertTrue(firstStar.isHittable)
            XCTAssertGreaterThanOrEqual(firstStar.frame.height, 44)
            XCTAssertGreaterThanOrEqual(firstStar.frame.width, 44)
            capture(preview ? "layout-large-type" : "layout-hidden-preview")
            app.terminate()
        }
    }

    func testLeavingSampleMailAsksFirst() {
        let app = launchSample(theme: "midnight")
        XCTAssertTrue(app.buttons["shell.boxes"].waitForExistence(timeout: 10))
        app.buttons["shell.boxes"].tap()
        let connect = app.buttons["boxes.connectServer"]
        XCTAssertTrue(reveal(connect, in: app))
        tapWhenSettled(connect)
        let keep = app.buttons["Keep exploring"]
        XCTAssertTrue(app.buttons["boxes.connectServer.confirm"].waitForExistence(timeout: 5))
        capture("39d-leave-sample-prompt")
        if keep.exists {
            keep.tap()
        } else {
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.12)).tap()
        }
        sleep(1)
        XCTAssertFalse(app.buttons["connect.sample"].exists, "Keep exploring signed the phone out")
        XCTAssertTrue(app.buttons["boxes.connectServer"].exists)
        app.terminate()
    }

    func testParityScreensRender() throws {
        let boxScreens: [(String, String)] = [
            ("boxes.rules", "30-rules"),
            ("boxes.owed", "31-owed"),
            ("boxes.focus", "32-focus"),
            ("boxes.promises", "33-promises"),
            ("boxes.deliveries", "34-deliveries"),
            ("boxes.activity", "35-activity"),
            ("boxes.analytics", "36-analytics"),
            ("boxes.ask", "37-ask"),
            ("boxes.mailbox.subscriptions", "38-subscriptions"),
            ("boxes.mailbox.sent", "39-sent"),
            ("boxes.mailbox.reply_later", "39b-reply-later"),
            ("boxes.mailbox.trash", "39c-trash"),
            ("boxes.mailbox.spam", "39e-spam"),
            ("boxes.mailbox.starred", "39f-starred"),
            ("boxes.mailbox.drafts", "39g-drafts"),
            ("boxes.mailbox.snoozed", "39h-snoozed")
        ]
        let countedBoxes = ["boxes.owed": "Owed", "boxes.promises": "Promises", "boxes.deliveries": "Deliveries"]
        let mailboxSubjects: [String: String] = [
            "boxes.mailbox.sent": "Re: API design discussion for sync cursors",
            "boxes.mailbox.trash": "Lunch moved to next week",
            "boxes.mailbox.spam": "You were picked for a $500 gift card",
            "boxes.mailbox.starred": "Saturday arrival details",
            "boxes.mailbox.drafts": "Weekend plans",
            "boxes.mailbox.snoozed": "Time to book your check-up"
        ]
        for (id, name) in boxScreens {
            let app = launchSample(theme: "midnight")
            XCTAssertTrue(app.buttons["shell.boxes"].waitForExistence(timeout: 10))
            app.buttons["shell.boxes"].tap()
            let row = app.buttons[id]
            XCTAssertTrue(reveal(row, in: app), "\(id) is not reachable in Boxes")
            if let title = countedBoxes[id] {
                XCTAssertTrue(
                    row.label.range(of: "^\(title), [1-9][0-9]*$", options: .regularExpression) != nil,
                    "\(id) shows no count: \(row.label)"
                )
            }
            tapWhenSettled(row)
            sleep(2)
            if let subject = mailboxSubjects[id] {
                let match = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", subject)).firstMatch
                XCTAssertTrue(match.waitForExistence(timeout: 5), "\(id) does not show \(subject)")
                XCTAssertFalse(
                    app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", "Invoice 2847")).firstMatch.exists,
                    "\(id) shows the inbox"
                )
            }
            capture(name)
            assertStillSignedIn(app, name)
            if id == "boxes.mailbox.drafts" {
                let draft = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", "Weekend plans")).firstMatch
                tapWhenSettled(draft)
                let body = app.descendants(matching: .any).matching(NSPredicate(format: "value CONTAINS %@", "Saturday works for us")).firstMatch
                XCTAssertTrue(body.waitForExistence(timeout: 5), "sample draft opens without its body")
                capture("39i-draft-open")
                assertStillSignedIn(app, "sample draft")
            }
            if id == "boxes.rules", app.buttons["rules.new"].waitForExistence(timeout: 3) {
                app.buttons["rules.new"].tap()
                sleep(2)
                capture("30b-rule-editor")
                assertStillSignedIn(app, "rule editor")
            }
            app.terminate()
        }

        let settingsScreens = SettingsScreens.all
        for (id, name) in settingsScreens {
            let app = launchSample(theme: "midnight")
            XCTAssertTrue(app.buttons["shell.boxes"].waitForExistence(timeout: 10))
            app.buttons["shell.boxes"].tap()
            let settingsRow = app.buttons.matching(NSPredicate(format: "label BEGINSWITH[c] 'Settings'")).firstMatch
            XCTAssertTrue(reveal(settingsRow, in: app))
            tapWhenSettled(settingsRow)
            sleep(1)
            let row = app.buttons[id]
            XCTAssertTrue(reveal(row, in: app), "\(id) is not reachable in Settings")
            tapWhenSettled(row)
            sleep(2)
            capture(name)
            assertStillSignedIn(app, name)
            app.terminate()
        }
    }

    func testLiveRemoteGatewayConnection() throws {
        guard let serverURL = ProcessInfo.processInfo.environment["MXR_LIVE_SERVER_URL"],
              let token = ProcessInfo.processInfo.environment["MXR_LIVE_ACCESS_TOKEN"],
              !serverURL.isEmpty, !token.isEmpty else {
            throw XCTSkip("Live gateway environment variables not set.")
        }

        let app = XCUIApplication()
        app.launchArguments = [
            "-mxr.inboxLayout", "<dict><key>startsByDate</key><true/></dict>",
            "-mxr.themeMode", "midnight"
        ]
        app.launchEnvironment["MXR_TEST_SERVER_URL"] = serverURL
        app.launchEnvironment["MXR_TEST_ACCESS_TOKEN"] = token
        app.launch()

        XCTAssertTrue(app.buttons["shell.boxes"].waitForExistence(timeout: 15))
        let conversation = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'inbox.thread.'")).firstMatch
        let hasRows = conversation.waitForExistence(timeout: 10)
        XCTAssertTrue(hasRows || app.staticTexts["Inbox is empty."].exists)
        XCTAssertFalse(app.staticTexts["Sample mail. Nothing here is real."].exists)
        capture("30-live-gateway-inbox")

        XCTAssertTrue(openBox("people", in: app))
        sleep(2)
        capture("31-live-gateway-people")

        app.buttons["shell.boxes"].tap()
        let inbox = app.buttons["boxes.mailbox.inbox"]
        XCTAssertTrue(reveal(inbox, in: app))
        tapWhenSettled(inbox)
        XCTAssertTrue(app.buttons["More"].waitForExistence(timeout: 5))
        if hasRows { XCTAssertTrue(conversation.waitForExistence(timeout: 10)) }
        capture("32-live-gateway-date-inbox")

        let accounts = app.buttons["All accounts"]
        XCTAssertTrue(accounts.waitForExistence(timeout: 5))
        accounts.tap()
        let account = app.buttons.matching(NSPredicate(format: "label CONTAINS '@' AND label ENDSWITH ')'")).firstMatch
        if account.waitForExistence(timeout: 3) {
            tapWhenSettled(account)
            XCTAssertTrue(accounts.waitForNonExistence(timeout: 5))
            XCTAssertTrue(conversation.waitForExistence(timeout: 10) || app.staticTexts["Inbox is empty."].exists)
            capture("33-live-gateway-account")
        }
    }
}

private enum SettingsScreens {
    static let all: [(String, String)] = [
        ("settings.section.compose", "40-compose"),
        ("settings.section.snippets", "41-snippets"),
        ("settings.section.languageModel", "42-language-model"),
        ("settings.section.voice", "43-voice"),
        ("settings.section.sound", "44-sound"),
        ("settings.section.marginalia", "45-marginalia"),
        ("settings.section.devices", "46-devices"),
        ("settings.system.jobs", "47-jobs"),
        ("settings.system.diagnostics", "48-diagnostics"),
        ("settings.system.invites", "49-invites"),
        ("settings.system.recovery", "50-recovery")
    ]
}
