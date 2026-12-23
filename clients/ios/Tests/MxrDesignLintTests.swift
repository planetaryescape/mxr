import Foundation
import Testing
@testable import Mxr

struct MxrDesignLintTests {
    @Test func dateFormattingMatchesNightDeskSpec() {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
        let locale = Locale(identifier: "en_GB")

        let base = Date(timeIntervalSince1970: 1_761_055_320)
        let twoHoursEarlier = base.addingTimeInterval(-7200)
        let todayFormatted = MXDate.received(twoHoursEarlier, now: base, calendar: cal, locale: locale)
        #expect(todayFormatted.hasPrefix("Today,"))
        #expect(todayFormatted.contains("2h ago"))

        let oldDate = Date(timeIntervalSince1970: 1_729_519_320)
        let oldFormatted = MXDate.received(oldDate, now: base, calendar: cal, locale: locale)
        #expect(oldFormatted.contains("2024"))
    }

    @Test func sourceFilesContainNoBannedAISymbolsOrEmDashes() throws {
        let sourcesDir = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("Sources")

        let enumerator = FileManager.default.enumerator(at: sourcesDir, includingPropertiesForKeys: nil)
        let bannedSymbols = ["\"sparkles\"", "\"wand.and.stars\"", "\"brain\"", "\"cpu\""]

        while let fileURL = enumerator?.nextObject() as? URL {
            guard fileURL.pathExtension == "swift" else { continue }
            let text = try String(contentsOf: fileURL, encoding: .utf8)
            for symbol in bannedSymbols {
                #expect(!text.contains(symbol), "Banned AI symbol \(symbol) found in \(fileURL.lastPathComponent)")
            }
            #expect(!text.contains("\u{2014}"), "Em dash found in \(fileURL.lastPathComponent)")
        }
    }

    @Test func allFourThemesResolveDistinctly() {
        let ids = MXThemeID.allCases
        #expect(ids.count == 4)
        #expect(MXTheme.midnight.isDark)
        #expect(MXTheme.eclipse.isDark)
        #expect(!MXTheme.light.isDark)
        #expect(!MXTheme.paper.isDark)
        #expect(MXTheme.paper.neutralMarks)
        #expect(!MXTheme.midnight.neutralMarks)
    }
}
