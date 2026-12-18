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

    private func launchSample(theme: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(en)", "-mxr.themeMode", theme]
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
        closeSheet(in: app)

        app.buttons["shell.boxes"].tap()
        XCTAssertTrue(app.buttons["boxes.people"].waitForExistence(timeout: 5))
        sleep(1)
        checkpoint("08-boxes", in: app)
        closeSheet(in: app)

        XCTAssertTrue(openBox("people", in: app))
        checkpoint("09-people", in: app)
        let patCell = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Pat Colleague'")).firstMatch
        if patCell.waitForExistence(timeout: 3) {
            patCell.tap()
            sleep(1)
            checkpoint("10-person-page", in: app)
            tapBack(in: app)
            sleep(1)
        }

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
        let inboxRow = app.buttons.matching(NSPredicate(format: "label BEGINSWITH[c] 'All inbox'")).firstMatch
        XCTAssertTrue(inboxRow.waitForExistence(timeout: 5))
        inboxRow.tap()
        sleep(1)
        checkpoint("16-all-inbox", in: app)
        let firstThread = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Pat Colleague' OR label CONTAINS[c] 'RustConf' OR label CONTAINS[c] 'Invoice'")).firstMatch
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
        XCTAssertFalse(app.buttons["Try with sample mail"].exists, "\(name) signed the phone out")
        XCTAssertFalse(app.buttons["boxes.connectServer.confirm"].exists, "\(name) opened the prompt to leave sample mail")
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
        XCTAssertFalse(app.buttons["Try with sample mail"].exists, "Keep exploring signed the phone out")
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
        app.launchEnvironment["MXR_TEST_SERVER_URL"] = serverURL
        app.launchEnvironment["MXR_TEST_ACCESS_TOKEN"] = token
        app.launch()

        XCTAssertTrue(app.buttons["shell.boxes"].waitForExistence(timeout: 15))
        sleep(3)
        XCTAssertFalse(app.staticTexts["Sample mail. Nothing here is real."].exists)
        capture("30-live-gateway-inbox")

        XCTAssertTrue(openBox("people", in: app))
        sleep(2)
        capture("31-live-gateway-people")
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
