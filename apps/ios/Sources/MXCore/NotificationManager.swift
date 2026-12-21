import Foundation
import UIKit
import UserNotifications

public struct MXNotificationCandidate: Sendable, Equatable {
    public let id: String
    public let title: String
    public let body: String
    public let deepLink: String
    public let category: String

    public init(id: String, title: String, body: String, deepLink: String, category: String) {
        self.id = id
        self.title = title
        self.body = body
        self.deepLink = deepLink
        self.category = category
    }
}

public struct MXNotificationPreferences: Codable, Sendable, Equatable {
    public var peopleEnabled: Bool
    public var todosEnabled: Bool
    public var importantEnabled: Bool
    public var codesEnabled: Bool
    public var updatesEnabled: Bool
    public var readingEnabled: Bool
    public var otherMailEnabled: Bool

    enum CodingKeys: String, CodingKey {
        case peopleEnabled = "people"
        case todosEnabled = "todos"
        case importantEnabled = "important"
        case codesEnabled = "codes"
        case updatesEnabled = "updates"
        case readingEnabled = "reading"
        case otherMailEnabled = "other_mail"
    }

    public init(
        peopleEnabled: Bool = true,
        todosEnabled: Bool = true,
        importantEnabled: Bool = true,
        codesEnabled: Bool = false,
        updatesEnabled: Bool = false,
        readingEnabled: Bool = false,
        otherMailEnabled: Bool = false
    ) {
        self.peopleEnabled = peopleEnabled
        self.todosEnabled = todosEnabled
        self.importantEnabled = importantEnabled
        self.codesEnabled = codesEnabled
        self.updatesEnabled = updatesEnabled
        self.readingEnabled = readingEnabled
        self.otherMailEnabled = otherMailEnabled
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.peopleEnabled = try container.decodeIfPresent(Bool.self, forKey: .peopleEnabled) ?? true
        self.todosEnabled = try container.decodeIfPresent(Bool.self, forKey: .todosEnabled) ?? true
        self.importantEnabled = try container.decodeIfPresent(Bool.self, forKey: .importantEnabled) ?? true
        self.codesEnabled = try container.decodeIfPresent(Bool.self, forKey: .codesEnabled) ?? false
        self.updatesEnabled = try container.decodeIfPresent(Bool.self, forKey: .updatesEnabled) ?? false
        self.readingEnabled = try container.decodeIfPresent(Bool.self, forKey: .readingEnabled) ?? false
        self.otherMailEnabled = try container.decodeIfPresent(Bool.self, forKey: .otherMailEnabled) ?? false
    }
}

@MainActor
@Observable
public final class MXNotificationManager {
    public static let shared = MXNotificationManager()

    public var authorizationStatus: UNAuthorizationStatus = .notDetermined
    public var apnsDeviceToken: String?
    public var serverPushConfigured: Bool?
    public var lastRegistrationError: String?
    public var lastPreferencesError: String?
    public var peopleEnabled: Bool {
        didSet { UserDefaults.standard.set(peopleEnabled, forKey: Keys.peopleEnabled) }
    }
    public var todosEnabled: Bool {
        didSet { UserDefaults.standard.set(todosEnabled, forKey: Keys.todosEnabled) }
    }
    public var importantEnabled: Bool {
        didSet { UserDefaults.standard.set(importantEnabled, forKey: Keys.importantEnabled) }
    }
    public var codesEnabled: Bool {
        didSet { UserDefaults.standard.set(codesEnabled, forKey: Keys.codesEnabled) }
    }
    public var updatesEnabled: Bool {
        didSet { UserDefaults.standard.set(updatesEnabled, forKey: Keys.updatesEnabled) }
    }
    public var readingEnabled: Bool {
        didSet { UserDefaults.standard.set(readingEnabled, forKey: Keys.readingEnabled) }
    }
    public var otherMailEnabled: Bool {
        didSet { UserDefaults.standard.set(otherMailEnabled, forKey: Keys.otherMailEnabled) }
    }

    private var pendingDeepLink: URL?

    public var onOpenDeepLink: (@MainActor (URL) -> Void)? {
        didSet {
            guard let handler = onOpenDeepLink, let pending = pendingDeepLink else { return }
            pendingDeepLink = nil
            handler(pending)
        }
    }

    public func deliverDeepLink(_ url: URL) {
        if let handler = onOpenDeepLink {
            pendingDeepLink = nil
            handler(url)
        } else {
            pendingDeepLink = url
        }
    }

    private enum Keys {
        static let peopleEnabled = "mxr.notify.people"
        static let todosEnabled = "mxr.notify.todos"
        static let importantEnabled = "mxr.notify.important"
        static let codesEnabled = "mxr.notify.codes"
        static let updatesEnabled = "mxr.notify.updates"
        static let readingEnabled = "mxr.notify.reading"
        static let otherMailEnabled = "mxr.notify.otherMail"
        static let notifiedIDs = "mxr.notify.deliveredIDs"
        static let apnsToken = "mxr.notify.apnsToken"
    }

    private init() {
        let d = UserDefaults.standard
        self.peopleEnabled = d.object(forKey: Keys.peopleEnabled) as? Bool ?? true
        self.todosEnabled = d.object(forKey: Keys.todosEnabled) as? Bool ?? true
        self.importantEnabled = d.object(forKey: Keys.importantEnabled) as? Bool ?? true
        self.codesEnabled = d.object(forKey: Keys.codesEnabled) as? Bool ?? false
        self.updatesEnabled = d.object(forKey: Keys.updatesEnabled) as? Bool ?? false
        self.readingEnabled = d.object(forKey: Keys.readingEnabled) as? Bool ?? false
        self.otherMailEnabled = d.object(forKey: Keys.otherMailEnabled) as? Bool ?? false
        self.apnsDeviceToken = d.string(forKey: Keys.apnsToken)
    }

    public var preferences: MXNotificationPreferences {
        MXNotificationPreferences(
            peopleEnabled: peopleEnabled,
            todosEnabled: todosEnabled,
            importantEnabled: importantEnabled,
            codesEnabled: codesEnabled,
            updatesEnabled: updatesEnabled,
            readingEnabled: readingEnabled,
            otherMailEnabled: otherMailEnabled
        )
    }

    public var statusLabel: String {
        switch authorizationStatus {
        case .authorized, .provisional, .ephemeral:
            if apnsDeviceToken != nil {
                if serverPushConfigured == true {
                    return "Instant push active"
                }
                if serverPushConfigured == false {
                    return "Background active (server APNs off)"
                }
                return "Push and background active"
            }
            return "Allowed on this phone"
        case .denied:
            return "Blocked in iOS Settings"
        case .notDetermined:
            return "Not enabled"
        @unknown default:
            return "Not enabled"
        }
    }

    public var isAuthorized: Bool {
        switch authorizationStatus {
        case .authorized, .provisional, .ephemeral:
            return true
        default:
            return false
        }
    }

    public func refreshStatus() async {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        authorizationStatus = settings.authorizationStatus
        if isAuthorized {
            UIApplication.shared.registerForRemoteNotifications()
        }
    }

    @discardableResult
    public func requestAuthorization() async -> Bool {
        do {
            let granted = try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])
            await refreshStatus()
            return granted
        } catch {
            await refreshStatus()
            return false
        }
    }

    @discardableResult
    public func requestAuthorizationIfNotDetermined() async -> Bool {
        if ProcessInfo.processInfo.environment["MXR_TEST_SAMPLE_MODE"] == "1"
            || ProcessInfo.processInfo.environment["MXR_TEST_DISABLE_NOTIFICATIONS"] == "1"
            || ProcessInfo.processInfo.environment["MXR_TEST_SERVER_URL"] != nil {
            await refreshStatus()
            return isAuthorized
        }
        await refreshStatus()
        guard authorizationStatus == .notDetermined else { return isAuthorized }
        return await requestAuthorization()
    }

    public func didRegisterForRemoteNotifications(deviceToken: Data) {
        let hex = deviceToken.map { String(format: "%02x", $0) }.joined()
        apnsDeviceToken = hex
        UserDefaults.standard.set(hex, forKey: Keys.apnsToken)
    }

    public func didFailToRegisterForRemoteNotifications(error: Error) {
        lastRegistrationError = error.localizedDescription
    }

    public func resetServerRegistrationState() {
        serverPushConfigured = nil
        lastRegistrationError = nil
        lastPreferencesError = nil
    }

    public func syncPushRegistration(with api: MxrAPIClient, isSampleMode: Bool) async {
        guard !isSampleMode, isAuthorized, let token = apnsDeviceToken, !token.isEmpty else { return }
        let bundleID = Bundle.main.bundleIdentifier ?? "xyz.planetaryescape.Mxr"
        #if DEBUG
        let sandbox = true
        #else
        let sandbox = false
        #endif
        do {
            let configured = try await api.registerPushDevice(
                deviceToken: token,
                bundleID: bundleID,
                sandbox: sandbox,
                preferences: preferences
            )
            serverPushConfigured = configured
            lastRegistrationError = nil
            lastPreferencesError = nil
        } catch {
            lastRegistrationError = error.localizedDescription
        }
    }

    public func syncPushPreferences(with api: MxrAPIClient, isSampleMode: Bool) async {
        guard !isSampleMode, isAuthorized else { return }
        do {
            _ = try await api.updatePushPreferences(deviceToken: apnsDeviceToken, preferences: preferences)
            lastPreferencesError = nil
        } catch {
            lastPreferencesError = error.localizedDescription
        }
    }

    public func unregisterPush(with api: MxrAPIClient, isSampleMode: Bool) async {
        defer { resetServerRegistrationState() }
        guard !isSampleMode, let token = apnsDeviceToken, !token.isEmpty else { return }
        try? await api.unregisterPushDevice(deviceToken: token)
    }

    public func sendTestNotification() async -> Bool {
        if !isAuthorized {
            let granted = await requestAuthorization()
            guard granted else { return false }
        }
        let content = UNMutableNotificationContent()
        content.title = "mxr notifications are active"
        content.body = "People, to-dos, and any categories you turn on will appear here."
        content.sound = .default
        content.userInfo = ["deep_link": "mxr://now"]
        let trigger = UNTimeIntervalNotificationTrigger(timeInterval: 1, repeats: false)
        let request = UNNotificationRequest(identifier: "mxr.test.\(UUID().uuidString)", content: content, trigger: trigger)
        do {
            try await UNUserNotificationCenter.current().add(request)
            return true
        } catch {
            return false
        }
    }

    public nonisolated static func collectNewCandidates(
        from now: MxrNowData,
        codes: [MxrOneTimeCode] = [],
        messages: MxrMessagesData? = nil,
        updates: MxrUpdatesDigestData? = nil,
        reading: MxrReadingEditionData? = nil,
        inboxRows: [MxrMessageRow] = [],
        preferences: MXNotificationPreferences,
        seenIDs: Set<String>
    ) -> [MXNotificationCandidate] {
        var candidates: [MXNotificationCandidate] = []
        var coveredThreads = Set<String>()
        if preferences.codesEnabled {
            for code in codes {
                let id = "code:\(code.message_id)"
                guard !seenIDs.contains(id) else { continue }
                let label = code.sender_name.isEmpty ? code.sender_host : code.sender_name
                candidates.append(MXNotificationCandidate(
                    id: id,
                    title: "\(label) sign-in code",
                    body: code.code,
                    deepLink: "mxr://now",
                    category: "code"
                ))
            }
        }
        if preferences.importantEnabled {
            for item in now.breakthroughs {
                coveredThreads.insert(item.thread_id)
                let id = "important:\(item.message_id)"
                guard !seenIDs.contains(id) else { continue }
                let sender = item.sender_name?.isEmpty == false ? (item.sender_name ?? item.sender_email) : item.sender_email
                let detail = item.why.isEmpty ? item.subject : item.why
                candidates.append(MXNotificationCandidate(
                    id: id,
                    title: sender,
                    body: detail.isEmpty ? "Important email" : detail,
                    deepLink: "mxr://thread/\(item.thread_id)",
                    category: "important"
                ))
            }
        }
        if preferences.peopleEnabled {
            if let messages, !messages.your_turn.isEmpty {
                for row in messages.your_turn {
                    guard let tid = row.primaryThreadID, !tid.isEmpty else { continue }
                    coveredThreads.insert(tid)
                    let id = "person:\(tid)"
                    guard !seenIDs.contains(id) else { continue }
                    let body = row.preview?.text ?? row.topics.first?.subject ?? "Waiting on your reply"
                    candidates.append(MXNotificationCandidate(
                        id: id,
                        title: row.title,
                        body: body.isEmpty ? "Waiting on your reply" : body,
                        deepLink: "mxr://thread/\(tid)",
                        category: "person"
                    ))
                }
            } else {
                for item in now.people.rows {
                    let row = item.row
                    coveredThreads.insert(row.thread_id)
                    let id = "person:\(row.thread_id)"
                    guard !seenIDs.contains(id) else { continue }
                    let sender = row.counterparty_name?.isEmpty == false ? (row.counterparty_name ?? row.counterparty_email) : row.counterparty_email
                    let body = row.subject.isEmpty ? row.reason : row.subject
                    candidates.append(MXNotificationCandidate(
                        id: id,
                        title: sender,
                        body: body.isEmpty ? "Waiting on your reply" : body,
                        deepLink: "mxr://thread/\(row.thread_id)",
                        category: "person"
                    ))
                }
            }
        }
        if preferences.todosEnabled {
            for item in now.due_soon.todos {
                let todo = item.todo
                if let tid = todo.thread_id { coveredThreads.insert(tid) }
                guard todo.overdue || todo.when_label.localizedCaseInsensitiveContains("today") else { continue }
                let id = "todo:\(todo.id)"
                guard !seenIDs.contains(id) else { continue }
                let detail = [todo.person_label ?? "", todo.when_label].filter { !$0.isEmpty }.joined(separator: " · ")
                candidates.append(MXNotificationCandidate(
                    id: id,
                    title: todo.title,
                    body: detail.isEmpty ? "Due soon" : detail,
                    deepLink: "mxr://todos",
                    category: "todo"
                ))
            }
        }
        if preferences.updatesEnabled, let updates {
            let lines = updates.needs_a_look + updates.changed + updates.routine + updates.since.lines
            for line in lines where line.unread ?? true {
                if let tid = line.latest_thread_id { coveredThreads.insert(tid) }
                let id = "update:\(line.id)"
                guard !seenIDs.contains(id) else { continue }
                let link = line.latest_thread_id.map { "mxr://thread/\($0)" } ?? "mxr://now"
                candidates.append(MXNotificationCandidate(
                    id: id,
                    title: line.source_name,
                    body: line.fact.isEmpty ? "New update" : line.fact,
                    deepLink: link,
                    category: "update"
                ))
            }
        }
        if preferences.readingEnabled, let reading {
            let items = reading.bands.flatMap(\.items).filter { !$0.on_later && !$0.opened }
            for item in items {
                coveredThreads.insert(item.thread_id)
                let id = "reading:\(item.item_key)"
                guard !seenIDs.contains(id) else { continue }
                candidates.append(MXNotificationCandidate(
                    id: id,
                    title: item.source.isEmpty ? item.sender_email : item.source,
                    body: item.title.isEmpty ? "New issue" : item.title,
                    deepLink: "mxr://reading",
                    category: "reading"
                ))
            }
        }
        if preferences.otherMailEnabled {
            for row in inboxRows where row.unread {
                guard !coveredThreads.contains(row.thread_id) else { continue }
                let id = "other:\(row.thread_id)"
                guard !seenIDs.contains(id) else { continue }
                let sender = row.sender.isEmpty ? (row.sender_detail ?? "New email") : row.sender
                let body = row.subject.isEmpty ? row.snippet : row.subject
                candidates.append(MXNotificationCandidate(
                    id: id,
                    title: sender,
                    body: body.isEmpty ? "New email" : body,
                    deepLink: "mxr://thread/\(row.thread_id)",
                    category: "other"
                ))
            }
        }
        return candidates
    }

    public func seedDeliveredIDs(
        from now: MxrNowData,
        codes: [MxrOneTimeCode] = [],
        messages: MxrMessagesData? = nil,
        updates: MxrUpdatesDigestData? = nil,
        reading: MxrReadingEditionData? = nil,
        inboxRows: [MxrMessageRow] = []
    ) {
        var seen = loadDeliveredIDs()
        for code in codes { seen.insert("code:\(code.message_id)") }
        for item in now.breakthroughs { seen.insert("important:\(item.message_id)") }
        for item in now.people.rows { seen.insert("person:\(item.row.thread_id)") }
        if let messages {
            for row in messages.your_turn {
                if let tid = row.primaryThreadID, !tid.isEmpty {
                    seen.insert("person:\(tid)")
                }
            }
        }
        for item in now.due_soon.todos { seen.insert("todo:\(item.todo.id)") }
        if let updates {
            for line in updates.needs_a_look + updates.changed + updates.routine + updates.since.lines {
                seen.insert("update:\(line.id)")
            }
        }
        if let reading {
            for item in reading.bands.flatMap(\.items) {
                seen.insert("reading:\(item.item_key)")
            }
        }
        for row in inboxRows where row.unread {
            seen.insert("other:\(row.thread_id)")
        }
        saveDeliveredIDs(seen)
    }

    public func processBackgroundNow(
        _ now: MxrNowData,
        codes: [MxrOneTimeCode] = [],
        messages: MxrMessagesData? = nil,
        updates: MxrUpdatesDigestData? = nil,
        reading: MxrReadingEditionData? = nil,
        inboxRows: [MxrMessageRow] = []
    ) async {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        guard settings.authorizationStatus == .authorized || settings.authorizationStatus == .provisional else {
            return
        }
        var seen = loadDeliveredIDs()
        let fresh = Self.collectNewCandidates(
            from: now,
            codes: codes,
            messages: messages,
            updates: updates,
            reading: reading,
            inboxRows: inboxRows,
            preferences: preferences,
            seenIDs: seen
        )
        guard !fresh.isEmpty else { return }
        for item in fresh.prefix(6) {
            let content = UNMutableNotificationContent()
            content.title = item.title
            content.body = item.body
            content.sound = .default
            content.userInfo = ["deep_link": item.deepLink]
            let request = UNNotificationRequest(identifier: "mxr.\(item.id)", content: content, trigger: nil)
            try? await UNUserNotificationCenter.current().add(request)
            seen.insert(item.id)
        }
        saveDeliveredIDs(seen)
    }

    private func loadDeliveredIDs() -> Set<String> {
        Set(UserDefaults.standard.stringArray(forKey: Keys.notifiedIDs) ?? [])
    }

    private func saveDeliveredIDs(_ ids: Set<String>) {
        let trimmed = Array(ids.suffix(500))
        UserDefaults.standard.set(trimmed, forKey: Keys.notifiedIDs)
    }
}

public final class MxrAppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate, @unchecked Sendable {
    public func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }

    public func application(
        _ application: UIApplication,
        didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
    ) {
        Task { @MainActor in
            MXNotificationManager.shared.didRegisterForRemoteNotifications(deviceToken: deviceToken)
        }
    }

    public func application(
        _ application: UIApplication,
        didFailToRegisterForRemoteNotificationsWithError error: Error
    ) {
        Task { @MainActor in
            MXNotificationManager.shared.didFailToRegisterForRemoteNotifications(error: error)
        }
    }

    public nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        let completion = UncheckedNotificationCompletionBox(completionHandler)
        Task { @MainActor in
            completion.value([.banner, .sound])
        }
    }

    public nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let link = response.notification.request.content.userInfo["deep_link"] as? String
            ?? response.notification.request.content.userInfo["url"] as? String
        let url = link.flatMap(URL.init(string:))
        let completion = UncheckedNotificationCompletionBox(completionHandler)
        Task { @MainActor in
            if let url {
                MXNotificationManager.shared.deliverDeepLink(url)
            }
            completion.value()
        }
    }
}

private final class UncheckedNotificationCompletionBox<Handler>: @unchecked Sendable {
    let value: Handler

    init(_ value: Handler) {
        self.value = value
    }
}
