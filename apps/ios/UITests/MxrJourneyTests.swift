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

    private func tapBack(in app: XCUIApplication) {
        let back = app.navigationBars.buttons.element(boundBy: 0)
        if back.waitForExistence(timeout: 2) {
            back.tap()
        }
    }

    private func showTab(_ name: String, in app: XCUIApplication) {
        let tab = app.tabBars.buttons[name]
        var attempts = 0
        while !tab.waitForExistence(timeout: 1) && attempts < 4 {
            let collapsedMore = app.tabBars.buttons["More"]
            if collapsedMore.exists {
                collapsedMore.tap()
                sleep(1)
                if tab.exists { break }
                app.swipeDown()
                sleep(1)
            } else {
                let backButton = app.navigationBars.buttons["BackButton"]
                if backButton.exists {
                    backButton.tap()
                } else {
                    tapBack(in: app)
                }
            }
            attempts += 1
        }
        tab.tap()
    }

    func testFullVisualJourneyAndScreenshots() {
        let onboardingApp = XCUIApplication()
        onboardingApp.launchArguments = ["-AppleLanguages", "(en)", "-mxr.themeMode", "midnight"]
        onboardingApp.launchEnvironment["MXR_TEST_RESET_KEYCHAIN"] = "1"
        onboardingApp.launch()
        XCTAssertTrue(onboardingApp.staticTexts["mxr"].waitForExistence(timeout: 10))
        capture("01-onboarding")
        onboardingApp.terminate()

        let app = XCUIApplication()
        app.launchArguments = ["-mxr.themeMode", "midnight"]
        app.launchEnvironment["MXR_TEST_SAMPLE_MODE"] = "1"
        app.launch()

        XCTAssertTrue(app.tabBars.buttons["Now"].waitForExistence(timeout: 10))
        sleep(1)
        capture("02-now-midnight")

        if app.buttons["New message"].waitForExistence(timeout: 3) {
            app.buttons["New message"].tap()
            sleep(1)
            capture("13-compose")
            if app.buttons["Close"].exists {
                app.buttons["Close"].tap()
            } else if app.buttons["Cancel"].exists {
                app.buttons["Cancel"].tap()
            } else {
                app.swipeDown()
            }
            sleep(1)
        }

        let searchButton = app.navigationBars.buttons["Search"]
        if searchButton.waitForExistence(timeout: 3) {
            searchButton.tap()
            sleep(1)
            capture("14-search")
            if app.buttons["Close"].exists {
                app.buttons["Close"].tap()
            } else if app.buttons["Done"].exists {
                app.buttons["Done"].tap()
            } else {
                tapBack(in: app)
            }
            sleep(1)
        }

        app.tabBars.buttons["Messages"].tap()
        sleep(1)
        capture("03-messages")

        let patCell = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Pat Colleague'")).firstMatch
        if patCell.waitForExistence(timeout: 3) {
            patCell.tap()
            sleep(1)
            capture("04-person-page")
            tapBack(in: app)
            sleep(1)
        }

        app.tabBars.buttons["To do"].tap()
        sleep(1)
        capture("05-todos")

        app.tabBars.buttons["Reading"].tap()
        sleep(1)
        capture("06-reading")

        let changelog = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'This Week in Rust' OR label CONTAINS[c] 'SQLite' OR label CONTAINS[c] 'Changelog'")).firstMatch
        if changelog.waitForExistence(timeout: 3) {
            changelog.tap()
            sleep(1)
            capture("07-newsletter-reader")
            tapBack(in: app)
            sleep(1)
        }

        app.tabBars.buttons["More"].tap()
        sleep(1)
        capture("08-more")

        let updatesRow = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Updates'")).firstMatch
        if updatesRow.waitForExistence(timeout: 3) {
            updatesRow.tap()
            sleep(1)
            capture("09-updates")
            tapBack(in: app)
            sleep(1)
        }

        let archiveRow = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Archive'")).firstMatch
        if archiveRow.waitForExistence(timeout: 3) {
            archiveRow.tap()
            sleep(1)
            capture("10-archive")
            tapBack(in: app)
            sleep(1)
        }

        let inboxRow = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Inbox'")).firstMatch
        if inboxRow.waitForExistence(timeout: 3) {
            inboxRow.tap()
            sleep(1)
            capture("11-inbox")
            let firstThread = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Pat Colleague' OR label CONTAINS[c] 'RustConf' OR label CONTAINS[c] 'Invoice'")).firstMatch
            if firstThread.waitForExistence(timeout: 3) {
                firstThread.tap()
                sleep(2)
                capture("12-thread-reader")
                tapBack(in: app)
                sleep(1)
            }
            tapBack(in: app)
            sleep(1)
        }

        app.swipeUp()
        sleep(1)
        let settingsRow = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Settings'")).firstMatch
        if settingsRow.waitForExistence(timeout: 3) {
            settingsRow.tap()
            sleep(1)
            capture("15-settings")

            let lightSwatch = app.buttons["Light"].firstMatch
            if lightSwatch.waitForExistence(timeout: 3) {
                lightSwatch.tap()
                sleep(1)
                showTab("Now", in: app)
                sleep(1)
                capture("16-now-light")
            }

            showTab("More", in: app)
            sleep(1)
            app.swipeUp()
            sleep(1)
            let settingsAgain = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Settings'")).firstMatch
            if settingsAgain.waitForExistence(timeout: 3) {
                settingsAgain.tap()
                sleep(1)
            }
            let paperSwatch = app.buttons["Paper"].firstMatch
            if paperSwatch.waitForExistence(timeout: 3) {
                paperSwatch.tap()
                sleep(1)
                showTab("Now", in: app)
                sleep(1)
                capture("17-now-paper")
            }

            showTab("More", in: app)
            sleep(1)
            app.swipeUp()
            sleep(1)
            let settingsThird = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Settings'")).firstMatch
            if settingsThird.waitForExistence(timeout: 3) {
                settingsThird.tap()
                sleep(1)
            }
            let eclipseSwatch = app.buttons["Eclipse"].firstMatch
            if eclipseSwatch.waitForExistence(timeout: 3) {
                eclipseSwatch.tap()
                sleep(1)
                showTab("Now", in: app)
                sleep(1)
                capture("18-now-eclipse")
            }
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

        XCTAssertTrue(app.tabBars.buttons["Now"].waitForExistence(timeout: 15))
        sleep(3)
        XCTAssertFalse(app.staticTexts["Sample mail. Nothing here is real."].exists)
        capture("19-live-gateway-now")

        app.tabBars.buttons["Messages"].tap()
        sleep(2)
        capture("20-live-gateway-messages")
    }
}
