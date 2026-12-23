import Foundation

public enum MXDate {
    public static func time(_ date: Date, calendar: Calendar = .current, locale: Locale = .current) -> String {
        date.formatted(style(calendar: calendar, locale: locale).hour(.defaultDigits(amPM: .abbreviated)).minute(.twoDigits))
    }

    public static func received(
        _ date: Date,
        now: Date = .now,
        calendar: Calendar = .current,
        locale: Locale = .current
    ) -> String {
        let clock = time(date, calendar: calendar, locale: locale)
        if calendar.isDate(date, inSameDayAs: now) {
            return "Today, \(clock) · \(relativeShort(date, now: now))"
        }
        let weekday = date.formatted(style(calendar: calendar, locale: locale).weekday(.abbreviated))
        var day = style(calendar: calendar, locale: locale).day().month(.abbreviated)
        if calendar.component(.year, from: date) != calendar.component(.year, from: now) {
            day = day.year(.defaultDigits)
        }
        return "\(weekday) \(date.formatted(day)), \(clock)"
    }

    public static func long(_ date: Date, calendar: Calendar = .current, locale: Locale = .current) -> String {
        date.formatted(
            style(calendar: calendar, locale: locale)
                .weekday(.wide)
                .day()
                .month(.wide)
                .year(.defaultDigits)
                .hour(.defaultDigits(amPM: .abbreviated))
                .minute(.twoDigits)
                .timeZone(.specificName(.short))
        )
    }

    public static func inbox(
        _ date: Date,
        now: Date = .now,
        calendar: Calendar = .current,
        locale: Locale = .current
    ) -> String {
        if calendar.isDate(date, inSameDayAs: now) {
            return time(date, calendar: calendar, locale: locale)
        }
        return shortDay(date, now: now, calendar: calendar, locale: locale)
    }

    public static func compact(
        _ date: Date,
        now: Date = .now,
        calendar: Calendar = .current,
        locale: Locale = .current
    ) -> String {
        let seconds = now.timeIntervalSince(date)
        if abs(seconds) < 60 { return "now" }
        let sameDay = calendar.isDate(date, inSameDayAs: now)
        if seconds > 0 && seconds < 3_600 { return "\(Int(seconds / 60))m" }
        if seconds > 0 && (sameDay || seconds < 12 * 3_600) { return "\(Int(seconds / 3_600))h" }
        if seconds < 0 && sameDay { return time(date, calendar: calendar, locale: locale) }
        return shortDay(date, now: now, calendar: calendar, locale: locale)
    }

    private static func shortDay(_ date: Date, now: Date, calendar: Calendar, locale: Locale) -> String {
        let days = dayDistance(from: date, to: now, calendar: calendar)
        if abs(days) < 7 {
            return date.formatted(style(calendar: calendar, locale: locale).weekday(.abbreviated))
        }
        if calendar.component(.year, from: date) == calendar.component(.year, from: now) {
            return date.formatted(style(calendar: calendar, locale: locale).day().month(.abbreviated))
        }
        return date.formatted(style(calendar: calendar, locale: locale).month(.abbreviated).year(.twoDigits))
    }

    public static func relativeShort(_ date: Date, now: Date = .now) -> String {
        let seconds = now.timeIntervalSince(date)
        let magnitude = abs(seconds)
        if magnitude < 60 { return "just now" }
        let amount: String
        switch magnitude {
        case ..<3_600: amount = "\(Int(magnitude / 60))m"
        case ..<86_400: amount = "\(Int(magnitude / 3_600))h"
        case ..<604_800: amount = "\(Int(magnitude / 86_400))d"
        case ..<2_592_000: amount = "\(Int(magnitude / 604_800))w"
        case ..<31_536_000: amount = "\(Int(magnitude / 2_592_000))mo"
        default: amount = "\(Int(magnitude / 31_536_000))y"
        }
        return seconds >= 0 ? "\(amount) ago" : "in \(amount)"
    }

    public static func parseISO8601(_ string: String) -> Date? {
        var scanner = MXRFC3339Scanner(Array(string.trimmingCharacters(in: .whitespaces).utf8))
        return scanner.parse()
    }

    static func dayDistance(from date: Date, to now: Date, calendar: Calendar) -> Int {
        let start = calendar.startOfDay(for: date)
        let end = calendar.startOfDay(for: now)
        return calendar.dateComponents([.day], from: start, to: end).day ?? 0
    }

    private static func style(calendar: Calendar, locale: Locale) -> Date.FormatStyle {
        Date.FormatStyle(date: .omitted, time: .omitted, locale: locale, calendar: calendar, timeZone: calendar.timeZone)
    }
}

struct MXRFC3339Scanner {
    private let bytes: [UInt8]
    private var index = 0

    private static let utc: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0) ?? .gmt
        return calendar
    }()

    init(_ bytes: [UInt8]) {
        self.bytes = bytes
    }

    mutating func parse() -> Date? {
        guard
            let year = digits(4), expect(UInt8(ascii: "-")),
            let month = digits(2), expect(UInt8(ascii: "-")),
            let day = digits(2),
            let separator = next(), separator == UInt8(ascii: "T") || separator == UInt8(ascii: "t") || separator == UInt8(ascii: " "),
            let hour = digits(2), expect(UInt8(ascii: ":")),
            let minute = digits(2), expect(UInt8(ascii: ":")),
            let second = digits(2)
        else { return nil }
        guard (1...12).contains(month), (1...31).contains(day), (0...23).contains(hour), (0...59).contains(minute), (0...60).contains(second) else {
            return nil
        }
        var fraction = 0.0
        if peek() == UInt8(ascii: ".") || peek() == UInt8(ascii: ",") {
            index += 1
            var scale = 0.1
            var count = 0
            while let byte = peek(), let value = digitValue(byte) {
                fraction += Double(value) * scale
                scale /= 10
                count += 1
                index += 1
            }
            guard count > 0 else { return nil }
        }
        guard let zone = next() else { return nil }
        var offsetSeconds = 0
        switch zone {
        case UInt8(ascii: "Z"), UInt8(ascii: "z"):
            offsetSeconds = 0
        case UInt8(ascii: "+"), UInt8(ascii: "-"):
            guard let offsetHours = digits(2) else { return nil }
            if peek() == UInt8(ascii: ":") { index += 1 }
            guard let offsetMinutes = digits(2), (0...23).contains(offsetHours), (0...59).contains(offsetMinutes) else { return nil }
            offsetSeconds = (offsetHours * 3_600 + offsetMinutes * 60) * (zone == UInt8(ascii: "-") ? -1 : 1)
        default:
            return nil
        }
        guard index == bytes.count else { return nil }
        let components = DateComponents(year: year, month: month, day: day, hour: hour, minute: minute, second: min(second, 59))
        guard
            let base = Self.utc.date(from: components),
            Self.utc.component(.day, from: base) == day
        else { return nil }
        return base.addingTimeInterval(fraction - TimeInterval(offsetSeconds) + (second == 60 ? 1 : 0))
    }

    private func peek() -> UInt8? {
        index < bytes.count ? bytes[index] : nil
    }

    private mutating func next() -> UInt8? {
        guard index < bytes.count else { return nil }
        defer { index += 1 }
        return bytes[index]
    }

    private mutating func expect(_ byte: UInt8) -> Bool {
        guard peek() == byte else { return false }
        index += 1
        return true
    }

    private mutating func digits(_ count: Int) -> Int? {
        guard index + count <= bytes.count else { return nil }
        var value = 0
        for offset in 0..<count {
            guard let digit = digitValue(bytes[index + offset]) else { return nil }
            value = value * 10 + digit
        }
        index += count
        return value
    }

    private func digitValue(_ byte: UInt8) -> Int? {
        byte >= UInt8(ascii: "0") && byte <= UInt8(ascii: "9") ? Int(byte - UInt8(ascii: "0")) : nil
    }
}
