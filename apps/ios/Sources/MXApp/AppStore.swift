import Foundation
import os
import SwiftUI
import UIKit

public enum AfterActionChoice: String, CaseIterable, Codable, Sendable, Identifiable {
    case nextItem
    case previousItem
    case backToList

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .nextItem: return "Next item"
        case .previousItem: return "Previous item"
        case .backToList: return "Back to the list"
        }
    }
}

public enum HTMLDefaultChoice: String, CaseIterable, Codable, Sendable, Identifiable {
    case auto
    case lightPage
    case original

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .auto: return "Choose for me"
        case .lightPage: return "Always Light page"
        case .original: return "Always Original"
        }
    }
}

public enum RemoteImagePolicy: String, CaseIterable, Codable, Sendable, Identifiable {
    case ask
    case always
    case never

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .ask: return "Ask"
        case .always: return "Always"
        case .never: return "Never"
        }
    }
}

public struct UndoToastState: Identifiable, Sendable {
    public let id = UUID()
    public let message: String
    public let glyphName: String
    public let canUndo: Bool
    public let duration: TimeInterval
    public let isUndoSendCountdown: Bool
    public let onUndo: (@MainActor @Sendable () async -> Void)?

    public init(
        message: String,
        glyphName: String = "checkmark",
        canUndo: Bool = true,
        duration: TimeInterval? = nil,
        isUndoSendCountdown: Bool = false,
        onUndo: (@MainActor @Sendable () async -> Void)? = nil
    ) {
        self.message = message
        self.glyphName = glyphName
        self.canUndo = canUndo
        self.duration = duration ?? (canUndo ? 8.0 : 5.0)
        self.isUndoSendCountdown = isUndoSendCountdown
        self.onUndo = onUndo
    }
}

public struct ComposeTrigger: Identifiable, Hashable, Sendable {
    public let id = UUID()
    public let kind: String
    public let messageID: String?
    public let threadID: String?
    public let initialTo: String?
    public let initialSubject: String?
    public let initialBody: String?
    public let draftID: String?
    public let initialAttachments: [InitialComposeAttachment]
    public let initialWarnings: [String]
    public let sharedPayloadID: String?
    var inlineReply: MailReplyDraft?

    public init(
        kind: String = "new",
        messageID: String? = nil,
        threadID: String? = nil,
        initialTo: String? = nil,
        initialSubject: String? = nil,
        initialBody: String? = nil,
        draftID: String? = nil,
        initialAttachments: [InitialComposeAttachment] = [],
        initialWarnings: [String] = [],
        sharedPayloadID: String? = nil
    ) {
        self.kind = kind
        self.messageID = messageID
        self.threadID = threadID
        self.initialTo = initialTo
        self.initialSubject = initialSubject
        self.initialBody = initialBody
        self.draftID = draftID
        self.initialAttachments = initialAttachments
        self.initialWarnings = initialWarnings
        self.sharedPayloadID = sharedPayloadID
    }
}

public struct ReplyOptimisticSnapshot: Sendable {
    let messagesData: MxrMessagesData?
    let nowData: MxrNowData?
    let mailboxCache: [String: MxrMailboxResponse]
    let drafts: [MxrDraftSummary]
}

@MainActor
@Observable
public final class AppStore {
    public let keychain = KeychainStore()
    @ObservationIgnored var saveCredentialsToKeychain: (MxrCredentials) throws -> Void = { try KeychainStore().save($0) }
    @ObservationIgnored private(set) var credentialsAwaitingSave = false
    @ObservationIgnored private var signOutGeneration = 0
    @ObservationIgnored private let credentialLogger = Logger(subsystem: "xyz.planetaryescape.Mxr", category: "credentials")
    public let cache: MxrCacheStore
    public let api: MxrAPIClient
    public let networkPath = MxrNetworkPath()
    @ObservationIgnored var prefetchTask: Task<Void, Never>?
    public let sse: MxrSSEClient

    public var credentials: MxrCredentials?
    private(set) var isSigningOut = false
    public var selectedAccountID: String? {
        didSet {
            guard selectedAccountID != oldValue else { return }
            mailboxCache.removeAll()
            litRowID = nil
            if isSampleMode {
                mailboxCache["inbox"] = SampleMailboxProvider.mailbox(
                    lensKind: "inbox", labelID: nil, savedQuery: nil, accountID: selectedAccountID
                )
            }
        }
    }

    public var themeModeRaw: String {
        didSet { UserDefaults.standard.set(themeModeRaw, forKey: "mxr.themeMode") }
    }
    public var systemDarkThemeRaw: String {
        didSet { UserDefaults.standard.set(systemDarkThemeRaw, forKey: "mxr.systemDarkTheme") }
    }
    public var systemLightThemeRaw: String {
        didSet { UserDefaults.standard.set(systemLightThemeRaw, forKey: "mxr.systemLightTheme") }
    }
    public var densityRaw: String {
        didSet { UserDefaults.standard.set(densityRaw, forKey: "mxr.density") }
    }
    public var readerFontOffset: Int {
        didSet { UserDefaults.standard.set(readerFontOffset, forKey: "mxr.readerFontOffset") }
    }
    var inboxLayout: InboxLayout {
        didSet { inboxLayout.save(to: .standard) }
    }
    public var showInboxSnippet: Bool {
        didSet { UserDefaults.standard.set(showInboxSnippet, forKey: "mxr.showInboxSnippet") }
    }
    public var afterActionRaw: String {
        didSet { UserDefaults.standard.set(afterActionRaw, forKey: "mxr.afterAction") }
    }
    public var mailSwipes: SwipeLayout {
        didSet { UserDefaults.standard.set(mailSwipes.raw, forKey: SwipeList.mail.defaultsKey) }
    }
    public var personSwipes: SwipeLayout {
        didSet { UserDefaults.standard.set(personSwipes.raw, forKey: SwipeList.person.defaultsKey) }
    }
    public var htmlDefaultRaw: String {
        didSet { UserDefaults.standard.set(htmlDefaultRaw, forKey: "mxr.htmlDefault") }
    }
    public var remoteImagePolicyRaw: String {
        didSet { UserDefaults.standard.set(remoteImagePolicyRaw, forKey: "mxr.remoteImagePolicy") }
    }
    public var undoSendSeconds: Int {
        didSet { UserDefaults.standard.set(undoSendSeconds, forKey: "mxr.undoSendSeconds") }
    }
    public var hapticsEnabled: Bool {
        didSet { UserDefaults.standard.set(hapticsEnabled, forKey: "mxr.hapticsEnabled") }
    }

    public var accounts: [MxrAccountSummary] = []
    public var accountAddresses: [String: [MxrAccountAddressItem]] = [:]
    public var freshness: MxrFreshnessData?
    public var rail: MxrRailData?
    public var codes: [MxrOneTimeCode] = []
    public var nowData: MxrNowData?
    public var arrivalsData: MxrArrivalsData?
    public var screenerQueue: [MxrScreenerQueueEntry] = []
    public var sampleScreenedSenders: Set<String> = []
    public var messagesData: MxrMessagesData?
    public var todosData: MxrTodoRunwayData?
    public var updatesData: MxrUpdatesDigestData?
    public var readingData: MxrReadingEditionData?
    public var recordsData: MxrRecordLedgerData?
    public var subscriptionsData: MxrRecordSubscriptionsData?
    public var corrections: [MxrCorrectionItem] = []
    public var mailboxCache: [String: MxrMailboxResponse] = [:]
    public var drafts: [MxrDraftSummary] = []
    public var snoozed: [MxrSnoozedItem] = []
    public var snoozePresets: [MxrSnoozePreset] = SampleMailboxProvider.snoozePresets()
    public var savedSearches: [MxrSavedSearch] = []
    public var recentSearches: [String] = []
    public var senderCanvasOverrides: [String: EmailCanvasMode] = [:]
    public var trustedImageSenders: Set<String> = []
    public var permissionPrompt: MxrPermissionRequired?
    public var boxCounts: MxrBoxCounts?

    public var isSyncing: Bool = false
    public var isOffline: Bool = false
    public var isSSEConnected: Bool = false
    public var lastSyncedAt: Date?
    public var lastErrorBanner: String?
    public var pendingOutboxCount: Int = 0
    public var mailRevision: Int = 0
    public var landedRowIDs: Set<String> = []
    public var litRowID: String?

    public var activeToast: UndoToastState?
    public var activeCompose: ComposeTrigger?
    var savedReplyRevision = 0
    public var showSyncSheet: Bool = false
    public var showSearchSheet: Bool = false
    public var pendingDeepLinkRoute: AppRoute?
    public var pendingHomeReset: Bool = false
    public var pendingSearchQuery: String?
    public var isSelectingRows: Bool = false
    public var messagesLoadFailed: Bool = false
    public var pendingShareID: String?

    private var toastDismissTask: Task<Void, Never>?
    @ObservationIgnored private var pendingStars = Set<String>()
    private var sseStarted: Bool = false
    @ObservationIgnored private var askListeners: [UUID: AsyncStream<MxrAskLiveEvent>.Continuation] = [:]
    @ObservationIgnored private var mailboxCacheOrder: [String] = []
    @ObservationIgnored nonisolated(unsafe) private var memoryWarningObserver: NSObjectProtocol?

    public init(
        api: MxrAPIClient = MxrAPIClient(),
        cache: MxrCacheStore = MxrCacheStore(),
        loadSavedCredentials: Bool = true
    ) {
        self.api = api
        self.cache = cache
        self.sse = MxrSSEClient(apiClient: api)
        let defaults = UserDefaults.standard
        self.themeModeRaw = defaults.string(forKey: "mxr.themeMode") ?? "midnight"
        self.systemDarkThemeRaw = defaults.string(forKey: "mxr.systemDarkTheme") ?? "midnight"
        self.systemLightThemeRaw = defaults.string(forKey: "mxr.systemLightTheme") ?? "light"
        self.densityRaw = defaults.string(forKey: "mxr.density") ?? "regular"
        self.readerFontOffset = defaults.integer(forKey: "mxr.readerFontOffset")
        self.inboxLayout = InboxLayout(defaults: defaults)
        self.showInboxSnippet = defaults.object(forKey: "mxr.showInboxSnippet") as? Bool ?? true
        self.afterActionRaw = defaults.string(forKey: "mxr.afterAction") ?? AfterActionChoice.nextItem.rawValue
        self.mailSwipes = SwipeLayout(raw: defaults.string(forKey: SwipeList.mail.defaultsKey), list: .mail)
        self.personSwipes = SwipeLayout(raw: defaults.string(forKey: SwipeList.person.defaultsKey), list: .person)
        self.htmlDefaultRaw = defaults.string(forKey: "mxr.htmlDefault") ?? HTMLDefaultChoice.auto.rawValue
        self.remoteImagePolicyRaw = defaults.string(forKey: "mxr.remoteImagePolicy") ?? RemoteImagePolicy.ask.rawValue
        self.undoSendSeconds = defaults.object(forKey: "mxr.undoSendSeconds") as? Int ?? 10
        self.hapticsEnabled = defaults.object(forKey: "mxr.hapticsEnabled") as? Bool ?? true
        self.recentSearches = defaults.stringArray(forKey: "mxr.recentSearches") ?? []
        if let trusted = defaults.stringArray(forKey: "mxr.trustedImageSenders") {
            self.trustedImageSenders = Set(trusted)
        }
        if let rawOverrides = defaults.dictionary(forKey: "mxr.senderCanvasOverrides") as? [String: String] {
            var parsed: [String: EmailCanvasMode] = [:]
            for (k, v) in rawOverrides {
                if let m = EmailCanvasMode(rawValue: v) { parsed[k] = m }
            }
            self.senderCanvasOverrides = parsed
        }

        self.memoryWarningObserver = NotificationCenter.default.addObserver(
            forName: UIApplication.didReceiveMemoryWarningNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.handleMemoryWarning()
            }
        }

        guard loadSavedCredentials else { return }

        if ProcessInfo.processInfo.environment["MXR_TEST_RESET_KEYCHAIN"] == "1" {
            keychain.delete()
        } else if let envURL = ProcessInfo.processInfo.environment["MXR_TEST_SERVER_URL"],
           let envToken = ProcessInfo.processInfo.environment["MXR_TEST_ACCESS_TOKEN"],
           !envURL.isEmpty, !envToken.isEmpty {
            let bootCreds = MxrCredentials(
                serverURL: envURL,
                accessToken: envToken,
                deviceName: UIDevice.current.name,
                isSampleMode: false
            )
            self.credentials = bootCreds
            Task { await self.bootstrapAuthenticated(bootCreds, verifyFirst: true) }
        } else if ProcessInfo.processInfo.environment["MXR_TEST_SAMPLE_MODE"] == "1" {
            self.enterSampleMode()
        } else if let saved = keychain.load() {
            self.credentials = saved
            Task { await self.bootstrapAuthenticated(saved, verifyFirst: false) }
        }
    }

    deinit {
        if let observer = memoryWarningObserver {
            NotificationCenter.default.removeObserver(observer)
        }
    }

    public var isConnected: Bool { credentials != nil }
    public var isSampleMode: Bool { credentials?.isSampleMode ?? false }
    public var afterAction: AfterActionChoice { AfterActionChoice(rawValue: afterActionRaw) ?? .nextItem }
    public var htmlDefault: HTMLDefaultChoice { HTMLDefaultChoice(rawValue: htmlDefaultRaw) ?? .auto }
    public var remoteImagePolicy: RemoteImagePolicy { RemoteImagePolicy(rawValue: remoteImagePolicyRaw) ?? .ask }

    public var selectedAccount: MxrAccountSummary? {
        guard let selectedAccountID else { return nil }
        return accounts.first { $0.id == selectedAccountID }
    }

    public func account(for id: String) -> MxrAccountSummary? {
        accounts.first { $0.id == id }
    }

    public func ownedAddresses(for accountID: String) -> Set<String> {
        var raw: [String] = []
        if !accountID.isEmpty {
            if let primary = account(for: accountID)?.email {
                raw.append(primary)
            }
            if let items = accountAddresses[accountID] {
                raw.append(contentsOf: items.map(\.email))
            }
        }
        if raw.isEmpty {
            raw.append(contentsOf: accounts.map(\.email))
            raw.append(contentsOf: accountAddresses.values.flatMap { $0.map(\.email) })
        }
        return Set(raw.map { ComposeAddress.bare($0).lowercased() }.filter { !$0.isEmpty })
    }

    public func updateAccountAddresses(_ items: [MxrAccountAddressItem], for accountID: String) async {
        accountAddresses[accountID] = items
        guard let creds = credentials, !creds.isSampleMode else { return }
        await cache.saveSnapshot(accountAddresses, key: "account_addresses", namespace: creds.cacheNamespace)
    }

    public func hasCapability(_ cap: String) -> Bool {
        credentials?.hasCapability(cap) ?? false
    }

    public func setSenderCanvasOverride(_ mode: EmailCanvasMode, for senderEmail: String) {
        let key = senderEmail.lowercased()
        senderCanvasOverrides[key] = mode
        let raw = senderCanvasOverrides.mapValues { $0.rawValue }
        UserDefaults.standard.set(raw, forKey: "mxr.senderCanvasOverrides")
    }

    public func trustRemoteImages(for senderEmail: String) {
        trustedImageSenders.insert(senderEmail.lowercased())
        UserDefaults.standard.set(Array(trustedImageSenders), forKey: "mxr.trustedImageSenders")
    }

    public func addRecentSearch(_ query: String) {
        let clean = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else { return }
        recentSearches.removeAll { $0.caseInsensitiveCompare(clean) == .orderedSame }
        recentSearches.insert(clean, at: 0)
        if recentSearches.count > 12 { recentSearches = Array(recentSearches.prefix(12)) }
        UserDefaults.standard.set(recentSearches, forKey: "mxr.recentSearches")
    }

    public func removeRecentSearch(_ query: String) {
        recentSearches.removeAll { $0 == query }
        UserDefaults.standard.set(recentSearches, forKey: "mxr.recentSearches")
    }

    public func enterSampleMode() {
        let sampleCreds = MxrCredentials(
            serverURL: "sample://local",
            accessToken: "sample",
            deviceName: UIDevice.current.name,
            workspaceID: "sample-workspace",
            recoveryGeneration: "1",
            isSampleMode: true
        )
        credentials = sampleCreds
        accounts = SampleMailboxProvider.accounts()
        accountAddresses = Dictionary(
            uniqueKeysWithValues: accounts.map { ($0.id, SampleSettingsProvider.addresses(accountID: $0.id)) }
        )
        freshness = SampleMailboxProvider.freshness()
        codes = SampleMailboxProvider.codes()
        nowData = SampleMailboxProvider.nowData()
        arrivalsData = SampleMailboxProvider.arrivals()
        screenerQueue = (arrivalsData?.not_sure ?? []).map {
            MxrScreenerQueueEntry(
                account_id: $0.account_id,
                sender_email: $0.sender_email,
                display_name: $0.sender_name,
                message_count: 1,
                latest_subject: $0.subject,
                latest_at: Date()
            )
        }
        sampleScreenedSenders = []
        messagesData = SampleMailboxProvider.messages()
        todosData = SampleMailboxProvider.todos()
        updatesData = SampleMailboxProvider.updates()
        readingData = SampleMailboxProvider.reading()
        recordsData = SampleMailboxProvider.records()
        subscriptionsData = SampleMailboxProvider.subscriptions()
        corrections = SampleMailboxProvider.corrections()
        mailboxCache["inbox"] = SampleMailboxProvider.mailboxInbox()
        boxCounts = nil
        snoozePresets = SampleMailboxProvider.snoozePresets()
        drafts = SampleMailboxProvider.drafts()
        snoozed = SampleMailboxProvider.snoozed()
        savedSearches = [
            MxrSavedSearch(name: "Invoices this year", query: "subject:invoice newer_than:365d"),
            MxrSavedSearch(name: "From Pat, has attachment", query: "from:pat@studio.example has:attachment")
        ]
        isOffline = false
        lastSyncedAt = Date()
        Task {
            if let rows = mailboxCache["inbox"]?.mailbox.groups.flatMap(\.rows) {
                await cache.indexMessages(rows, namespace: sampleCreds.cacheNamespace)
            }
        }
    }

    public func connectWithAccessKey(serverURL: String, accessToken: String, deviceName: String) async throws {
        let verified = try await api.authenticate(serverURL: serverURL, accessToken: accessToken, deviceName: deviceName)
        try keychain.save(verified)
        credentials = verified
        await bootstrapAuthenticated(verified, verifyFirst: false)
    }

    public func completePairing(
        serverURL: String,
        client: MxrRegisteredClient,
        secrets: PairingDraftSecrets,
        deviceName: String
    ) async throws {
        let token = "\(client.client_id):\(secrets.mailSecret)"
        let verified = try await api.authenticate(serverURL: serverURL, accessToken: token, deviceName: deviceName)
        let withCleanup = MxrCredentials(
            serverURL: verified.serverURL,
            accessToken: verified.accessToken,
            deviceName: deviceName,
            clientID: client.client_id,
            cleanupSecret: secrets.cleanupSecret,
            workspaceID: verified.workspaceID,
            recoveryGeneration: verified.recoveryGeneration,
            capabilities: client.capabilities.isEmpty ? verified.capabilities : client.capabilities,
            isSampleMode: false
        )
        await api.updateCredentials(withCleanup)
        try keychain.save(withCleanup)
        credentials = withCleanup
        await bootstrapAuthenticated(withCleanup, verifyFirst: false)
    }

    public func signOut() async {
        guard !isSigningOut else { return }
        isSigningOut = true
        signOutGeneration &+= 1
        defer { isSigningOut = false }
        prefetchTask?.cancel()
        prefetchTask = nil
        activeCompose = nil
        dismissToast()
        await sse.stop()
        sseStarted = false
        if let creds = credentials, !creds.isSampleMode {
            await MXNotificationManager.shared.unregisterPush(with: api, isSampleMode: false)
            await api.deregisterSelf()
            await cache.clearNamespace(creds.cacheNamespace)
        } else {
            MXNotificationManager.shared.resetServerRegistrationState()
        }
        keychain.delete()
        credentialsAwaitingSave = false
        await api.updateCredentials(nil)
        credentials = nil
        StagedMailAttachment.clearTemporaryCopies()
        accounts = []
        accountAddresses = [:]
        selectedAccountID = nil
        freshness = nil
        nowData = nil
        arrivalsData = nil
        screenerQueue = []
        messagesData = nil
        todosData = nil
        updatesData = nil
        readingData = nil
        recordsData = nil
        subscriptionsData = nil
        mailboxCache = [:]
        mailboxCacheOrder = []
        drafts = []
        snoozed = []
        boxCounts = nil
        permissionPrompt = nil
        isOffline = false
        isSSEConnected = false
    }

    func syncClientCredentials() {
        if let updated = api.currentCredentials(), adoptClientCredentials(updated) { return }
        if credentialsAwaitingSave, let credentials { persistCredentials(credentials) }
    }

    @discardableResult
    func adoptClientCredentials(_ updated: MxrCredentials) -> Bool {
        guard !isSigningOut, let current = credentials, updated != current,
              updated.serverURL == current.serverURL, updated.accessToken == current.accessToken else { return false }
        credentials = updated
        persistCredentials(updated)
        return true
    }

    private func persistCredentials(_ creds: MxrCredentials) {
        guard !isSigningOut, !creds.isSampleMode else { return }
        do {
            try saveCredentialsToKeychain(creds)
            credentialsAwaitingSave = false
        } catch {
            credentialsAwaitingSave = true
            credentialLogger.error("Saving credentials failed and will be retried: \(error.localizedDescription, privacy: .public)")
        }
    }

    public func bootstrapAuthenticated(_ creds: MxrCredentials, verifyFirst: Bool) async {
        if creds.isSampleMode {
            enterSampleMode()
            return
        }
        await api.updateCredentials(creds)
        await api.observeWorkspaceChanges { [weak self] _ in
            Task { @MainActor in self?.syncClientCredentials() }
        }
        if verifyFirst {
            let generation = signOutGeneration
            let verified = try? await api.authenticate(
                serverURL: creds.serverURL,
                accessToken: creds.accessToken,
                deviceName: creds.deviceName
            )
            guard generation == signOutGeneration else {
                if credentials == nil { await api.updateCredentials(nil) }
                return
            }
            if let verified {
                credentials = verified
                persistCredentials(verified)
            }
        }
        await hydrateFromCache(namespace: (credentials ?? creds).cacheNamespace)
        await refreshAll()
        startSSEIfNeeded()
    }

    private func hydrateFromCache(namespace: String) async {
        if let snap = await cache.loadSnapshot([MxrAccountSummary].self, key: "accounts", namespace: namespace) {
            accounts = snap.value
        }
        if let snap = await cache.loadSnapshot([String: [MxrAccountAddressItem]].self, key: "account_addresses", namespace: namespace) {
            accountAddresses = snap.value
        }
        if let snap = await cache.loadSnapshot(MxrFreshnessData.self, key: "freshness", namespace: namespace) {
            freshness = snap.value
            lastSyncedAt = snap.updatedAt
        }
        if let snap = await cache.loadSnapshot(MxrNowData.self, key: "now", namespace: namespace) {
            nowData = snap.value
        }
        if let snap = await cache.loadSnapshot(MxrArrivalsData.self, key: "arrivals", namespace: namespace) {
            arrivalsData = snap.value
        }
        if let snap = await cache.loadSnapshot([MxrScreenerQueueEntry].self, key: "screener_queue", namespace: namespace) {
            screenerQueue = snap.value
        }
        if let snap = await cache.loadSnapshot(MxrMessagesData.self, key: "messages", namespace: namespace) {
            messagesData = snap.value
        }
        if let snap = await cache.loadSnapshot(MxrTodoRunwayData.self, key: "todos", namespace: namespace) {
            todosData = snap.value
        }
        if let snap = await cache.loadSnapshot(MxrUpdatesDigestData.self, key: "updates", namespace: namespace) {
            updatesData = snap.value
        }
        if let snap = await cache.loadSnapshot(MxrReadingEditionData.self, key: "reading", namespace: namespace) {
            readingData = snap.value
        }
        if let snap = await cache.loadSnapshot(MxrRecordLedgerData.self, key: "records", namespace: namespace) {
            recordsData = snap.value
        }
        if let snap = await cache.loadSnapshot(MxrMailboxResponse.self, key: "mailbox:inbox", namespace: namespace),
           selectedAccountID == nil, mailboxCache["inbox"] == nil, credentials?.cacheNamespace == namespace {
            mailboxCache["inbox"] = snap.value
        }
        await restoreBoxCounts(namespace: namespace)
        pendingOutboxCount = await cache.listPendingActions(namespace: namespace).count
    }

    public func refreshAll() async {
        guard let creds = credentials else { return }
        if creds.isSampleMode {
            lastSyncedAt = Date()
            return
        }
        syncClientCredentials()
        isSyncing = true
        defer { isSyncing = false }
        if messagesData == nil { messagesLoadFailed = false }

        let ns = creds.cacheNamespace
        let scope = selectedAccountID

        do {
            async let accTask = api.fetchAccounts()
            async let freshTask = api.fetchFreshness(accountID: scope)
            async let nowTask = api.fetchNow(accountID: scope)
            async let arrTask = api.fetchArrivals(accountID: scope)
            async let codesTask = api.fetchCodes(accountID: scope)
            async let msgsTask: MxrMessagesData? = try? await api.fetchMessages(accountID: scope)

            let (accs, fresh, now, arr, cds) = try await (accTask, freshTask, nowTask, arrTask, codesTask)
            let msgs = await msgsTask
            accounts = accs
            freshness = fresh
            nowData = now
            arrivalsData = arr
            codes = cds
            if let msgs {
                messagesData = msgs
                messagesLoadFailed = false
            } else {
                messagesLoadFailed = messagesData == nil
            }
            isOffline = false
            lastErrorBanner = nil
            lastSyncedAt = Date()
            mailRevision &+= 1
            MXNotificationManager.shared.seedDeliveredIDs(from: now, codes: cds)
            Task { await syncPushRegistration() }

            syncClientCredentials()

            await cache.saveSnapshot(accs, key: "accounts", namespace: ns)
            await cache.saveSnapshot(fresh, key: "freshness", namespace: ns)
            await cache.saveSnapshot(now, key: "now", namespace: ns)
            await cache.saveSnapshot(arr, key: "arrivals", namespace: ns)
            if let msgs {
                await cache.saveSnapshot(msgs, key: "messages", namespace: ns)
            }

            await flushOutbox()

            Task { [weak self] in
                await self?.refreshSecondaryModes(includeMessages: msgs == nil)
            }
        } catch let err as MxrAPIError {
            handleAPIError(err)
            messagesLoadFailed = messagesData == nil
        } catch {
            isOffline = true
            lastErrorBanner = error.localizedDescription
            messagesLoadFailed = messagesData == nil
        }
    }

    public func refreshSecondaryModes(includeMessages: Bool = true) async {
        guard let creds = credentials, !creds.isSampleMode else { return }
        let ns = creds.cacheNamespace
        let scope = selectedAccountID

        if includeMessages {
            if let msgs = try? await api.fetchMessages(accountID: scope) {
                messagesData = msgs
                messagesLoadFailed = false
                await cache.saveSnapshot(msgs, key: "messages", namespace: ns)
            } else {
                messagesLoadFailed = messagesData == nil
            }
        }
        if let tds = try? await api.fetchTodos(accountID: scope) {
            todosData = tds
            await cache.saveSnapshot(tds, key: "todos", namespace: ns)
        }
        if let upds = try? await api.fetchUpdates(accountID: scope) {
            updatesData = upds
            await cache.saveSnapshot(upds, key: "updates", namespace: ns)
        }
        if let rd = try? await api.fetchReading(accountID: scope) {
            readingData = rd
            await cache.saveSnapshot(rd, key: "reading", namespace: ns)
        }
        if let recs = try? await api.fetchRecords(accountID: scope) {
            recordsData = recs
            await cache.saveSnapshot(recs, key: "records", namespace: ns)
        }
        if let subs = try? await api.fetchRecordSubscriptions(accountID: scope) {
            subscriptionsData = subs
        }
        guard selectedAccountID == scope, credentials?.cacheNamespace == ns else { return }
        _ = await loadMailbox(lensKind: "inbox")
        if let presets = try? await api.fetchSnoozePresets(), !presets.isEmpty {
            snoozePresets = presets
        }
        if let saved = try? await api.fetchSavedSearches() {
            savedSearches = saved
        }
        if let dr = try? await api.fetchDrafts() {
            drafts = dr
        }
        if let sn = try? await api.fetchSnoozed() {
            snoozed = sn
        }
        if let corr = try? await api.fetchCorrections(accountID: scope) {
            corrections = corr
        }
        await refreshScreenerQueue(scope: scope, namespace: ns)
        if let r = try? await api.fetchRail() {
            rail = r
        }
        if let now = nowData {
            let inboxRows = mailboxCache["inbox"]?.mailbox.groups.flatMap(\.rows) ?? []
            MXNotificationManager.shared.seedDeliveredIDs(
                from: now,
                codes: codes,
                messages: messagesData,
                updates: updatesData,
                reading: readingData,
                inboxRows: inboxRows
            )
        }
        await refreshAccountAddresses(namespace: ns)
        schedulePrefetch()
    }

    private func refreshScreenerQueue(scope: String?, namespace: String) async {
        let targetAccounts = scope.map { [$0] } ?? accounts.filter(\.enabled).map(\.id)
        guard !targetAccounts.isEmpty else {
            screenerQueue = []
            return
        }
        var collected: [MxrScreenerQueueEntry] = []
        var fetchedAny = false
        for accountID in targetAccounts {
            guard credentials?.cacheNamespace == namespace, selectedAccountID == scope else { return }
            if let entries = try? await api.fetchScreenerQueue(accountID: accountID, limit: 100) {
                collected.append(contentsOf: entries)
                fetchedAny = true
            }
        }
        guard fetchedAny, credentials?.cacheNamespace == namespace, selectedAccountID == scope else { return }
        collected.sort { $0.latest_at > $1.latest_at }
        screenerQueue = collected
        await cache.saveSnapshot(collected, key: "screener_queue", namespace: namespace)
    }

    private func refreshAccountAddresses(namespace: String) async {
        let currentAccounts = accounts
        guard !currentAccounts.isEmpty else { return }
        var updated = accountAddresses
        let validIDs = Set(currentAccounts.map(\.id))
        updated = updated.filter { validIDs.contains($0.key) }
        var fetchedAny = false
        for account in currentAccounts {
            guard credentials?.cacheNamespace == namespace else { return }
            if let items = try? await api.fetchAccountAddresses(accountID: account.id) {
                updated[account.id] = items
                fetchedAny = true
            }
        }
        guard fetchedAny, credentials?.cacheNamespace == namespace else { return }
        accountAddresses = updated
        await cache.saveSnapshot(updated, key: "account_addresses", namespace: namespace)
    }

    private func mailboxSnapshotKey(_ key: String, accountID: String?) -> String {
        accountID.map { "account:\($0):mailbox:\(key)" } ?? "mailbox:\(key)"
    }

    var inboxPageSize: Int {
        let groups = mailboxCache["inbox"]?.mailbox.groups ?? []
        return min(max(50, groups.reduce(0) { $0 + $1.rows.count }), 500)
    }

    public func storeMailboxPage(_ page: MxrMailboxResponse, forKey key: String) {
        mailboxCache[key] = page
        if key != "inbox" {
            mailboxCacheOrder.removeAll { $0 == key }
            mailboxCacheOrder.append(key)
            while mailboxCacheOrder.count > 4 {
                let evicted = mailboxCacheOrder.removeFirst()
                mailboxCache.removeValue(forKey: evicted)
            }
        }
    }

    public func handleMemoryWarning() {
        let inbox = mailboxCache["inbox"]
        mailboxCache.removeAll()
        mailboxCacheOrder.removeAll()
        if let inbox {
            mailboxCache["inbox"] = inbox
        }
        let cacheStore = self.cache
        Task {
            await cacheStore.pruneStorage()
        }
    }

    public func loadMailbox(lensKind: String, labelID: String? = nil) async -> MxrMailboxResponse? {
        let key = mailboxKey(lensKind: lensKind, labelID: labelID)
        if isSampleMode {
            let savedQuery = lensKind == "saved_search" ? savedSearches.first { $0.name == labelID }?.query : nil
            let page = SampleMailboxProvider.mailbox(lensKind: lensKind, labelID: labelID, savedQuery: savedQuery, accountID: selectedAccountID)
            storeMailboxPage(page, forKey: key)
            return page
        }
        guard let creds = credentials else { return nil }
        let scope = selectedAccountID
        let snapshotKey = mailboxSnapshotKey(key, accountID: scope)
        let limit = key == "inbox" ? inboxPageSize : 50
        do {
            let resp = try await api.fetchMailbox(lensKind: lensKind, labelID: labelID, accountID: scope, limit: limit)
            guard selectedAccountID == scope, credentials?.cacheNamespace == creds.cacheNamespace else { return nil }
            if key == "inbox", inboxPageSize > limit { return mailboxCache[key] }
            storeMailboxPage(resp, forKey: key)
            await cache.saveSnapshot(resp, key: snapshotKey, namespace: creds.cacheNamespace)
            await cache.indexMessages(resp.mailbox.groups.flatMap(\.rows), namespace: creds.cacheNamespace)
            return resp
        } catch {
            guard selectedAccountID == scope, credentials?.cacheNamespace == creds.cacheNamespace else { return nil }
            if mailboxCache[key] == nil,
               let saved = await cache.loadSnapshot(MxrMailboxResponse.self, key: snapshotKey, namespace: creds.cacheNamespace),
               selectedAccountID == scope, credentials?.cacheNamespace == creds.cacheNamespace, mailboxCache[key] == nil {
                storeMailboxPage(saved.value, forKey: key)
            }
            return mailboxCache[key]
        }
    }

    public func loadThread(threadID: String) async -> MxrThreadResponse? {
        if isSampleMode {
            return SampleMailboxProvider.thread(for: threadID)
        }
        guard let creds = credentials else { return nil }
        let ns = creds.cacheNamespace
        do {
            let resp = try await api.fetchThread(threadID: threadID)
            await cache.saveSnapshot(resp, key: "thread:\(threadID)", namespace: ns)
            return resp
        } catch {
            return await cache.loadSnapshot(MxrThreadResponse.self, key: "thread:\(threadID)", namespace: ns)?.value
        }
    }

    public func refreshAfterSend(draftID: String? = nil, threadID: String? = nil) async {
        if let draftID {
            drafts.removeAll { $0.id == draftID }
        }
        guard let creds = credentials else {
            mailRevision &+= 1
            return
        }
        if creds.isSampleMode {
            lastSyncedAt = Date()
            mailRevision &+= 1
            return
        }
        let ns = creds.cacheNamespace
        let scope = selectedAccountID

        async let msgsTask: MxrMessagesData? = try? await api.fetchMessages(accountID: scope)
        async let nowTask: MxrNowData? = try? await api.fetchNow(accountID: scope)
        async let inboxTask = loadMailbox(lensKind: "inbox")
        async let draftsTask: [MxrDraftSummary]? = try? await api.fetchDrafts()
        async let freshTask: MxrFreshnessData? = try? await api.fetchFreshness(accountID: scope)
        async let threadTask: MxrThreadResponse? = Self.fetchOptionalThread(api: api, threadID: threadID)

        let (msgs, now, _, dr, fresh, thread) = await (msgsTask, nowTask, inboxTask, draftsTask, freshTask, threadTask)
        guard credentials?.cacheNamespace == ns, selectedAccountID == scope else { return }
        if let msgs {
            messagesData = msgs
            messagesLoadFailed = false
            await cache.saveSnapshot(msgs, key: "messages", namespace: ns)
        }
        if let now {
            nowData = now
            await cache.saveSnapshot(now, key: "now", namespace: ns)
        }
        if let dr {
            drafts = dr
        }
        if let fresh {
            freshness = fresh
            await cache.saveSnapshot(fresh, key: "freshness", namespace: ns)
        }
        if let threadID, let thread {
            await cache.saveSnapshot(thread, key: "thread:\(threadID)", namespace: ns)
        }
        lastSyncedAt = Date()
        mailRevision &+= 1
    }

    private nonisolated static func fetchOptionalThread(api: MxrAPIClient, threadID: String?) async -> MxrThreadResponse? {
        guard let threadID else { return nil }
        return try? await api.fetchThread(threadID: threadID)
    }

    public func markThreadRepliedOptimistically(
        threadID: String,
        draftID: String? = nil,
        removeFromMailboxes: Bool = false
    ) -> ReplyOptimisticSnapshot {
        let snapshot = ReplyOptimisticSnapshot(
            messagesData: messagesData,
            nowData: nowData,
            mailboxCache: mailboxCache,
            drafts: drafts
        )
        if let draftID {
            drafts.removeAll { $0.id == draftID }
        }
        if let msgs = messagesData {
            var remainingYourTurn: [MxrMessagesRow] = []
            var demoted: [MxrMessagesRow] = []
            for row in msgs.your_turn {
                guard row.topics.contains(where: { $0.thread_id == threadID }) else {
                    remainingYourTurn.append(row)
                    continue
                }
                let updatedTopics = row.topics.map { topic -> MxrMessagesTopic in
                    guard topic.thread_id == threadID else { return topic }
                    return MxrMessagesTopic(
                        account_id: topic.account_id,
                        thread_id: topic.thread_id,
                        subject: topic.subject,
                        shape: topic.shape,
                        state: "waiting",
                        last_at: Date(),
                        message_count: topic.message_count + 1,
                        with: topic.with,
                        message_ids: topic.message_ids,
                        reply_to_message_id: topic.reply_to_message_id
                    )
                }
                let stillYourTurn = updatedTopics.contains { $0.state == "your_turn" }
                let nextDraft = row.draft?.thread_id == threadID ? nil : row.draft
                let updatedRow = MxrMessagesRow(
                    id: row.id,
                    kind: row.kind,
                    account_id: row.account_id,
                    band: stillYourTurn ? row.band : "recent",
                    title: row.title,
                    person: row.person,
                    members: row.members,
                    closeness: row.closeness,
                    your_turn: stillYourTurn,
                    last_at: Date(),
                    turn_since: stillYourTurn ? row.turn_since : nil,
                    preview: row.preview,
                    draft: nextDraft,
                    topics: stillYourTurn ? updatedTopics.sorted { ($0.state == "your_turn" ? 0 : 1) < ($1.state == "your_turn" ? 0 : 1) } : updatedTopics,
                    pace_label: row.pace_label,
                    overdue: stillYourTurn ? row.overdue : false,
                    pinned: row.pinned,
                    unread: stillYourTurn ? row.unread : false,
                    why: row.why
                )
                if stillYourTurn {
                    remainingYourTurn.append(updatedRow)
                } else {
                    demoted.append(updatedRow)
                }
            }
            let clearDraft: (MxrMessagesRow) -> MxrMessagesRow = { row in
                guard row.draft?.thread_id == threadID else { return row }
                return MxrMessagesRow(
                    id: row.id,
                    kind: row.kind,
                    account_id: row.account_id,
                    band: row.band,
                    title: row.title,
                    person: row.person,
                    members: row.members,
                    closeness: row.closeness,
                    your_turn: row.your_turn,
                    last_at: row.last_at,
                    turn_since: row.turn_since,
                    preview: row.preview,
                    draft: nil,
                    topics: row.topics,
                    pace_label: row.pace_label,
                    overdue: row.overdue,
                    pinned: row.pinned,
                    unread: row.unread,
                    why: row.why
                )
            }
            let existingIDs = Set(msgs.pinned.map(\.id) + msgs.recent.map(\.id))
            let addedRecent = demoted.filter { !existingIDs.contains($0.id) }
            messagesData = MxrMessagesData(
                generated_at: msgs.generated_at,
                header: msgs.header,
                your_turn: remainingYourTurn,
                your_turn_split: msgs.your_turn_split,
                pinned: msgs.pinned.map(clearDraft),
                recent: addedRecent + msgs.recent.map(clearDraft),
                quiet: msgs.quiet.map(clearDraft),
                recent_total: msgs.recent_total + UInt32(addedRecent.count),
                quiet_total: msgs.quiet_total,
                matched: msgs.matched,
                row_count: UInt32(remainingYourTurn.count),
                thread_count: msgs.thread_count,
                empty_state: msgs.empty_state,
                merge_suggestion_count: msgs.merge_suggestion_count
            )
        }
        if let now = nowData {
            let filteredPeople = now.people.rows.filter { $0.row.thread_id != threadID }
            nowData = MxrNowData(
                generated_at: now.generated_at,
                header: now.header,
                headline: now.headline,
                people: MxrNowPeopleData(
                    rows: filteredPeople,
                    total: UInt32(filteredPeople.count),
                    split: now.people.split,
                    more_line: now.people.more_line,
                    overload_line: now.people.overload_line
                ),
                due_soon: now.due_soon,
                updates: now.updates,
                reading: now.reading,
                not_now: now.not_now,
                item_count: UInt32(filteredPeople.count + now.due_soon.todos.count + now.breakthroughs.filter { $0.thread_id != threadID }.count),
                empty_state: now.empty_state,
                next_at: now.next_at,
                coming_up: now.coming_up,
                breakthroughs: now.breakthroughs.filter { $0.thread_id != threadID },
                unaccounted: now.unaccounted
            )
        }
        if removeFromMailboxes {
            removeThreadsFromMailboxes([threadID])
        }
        return snapshot
    }

    public func restoreReplySnapshot(_ snapshot: ReplyOptimisticSnapshot) {
        messagesData = snapshot.messagesData
        nowData = snapshot.nowData
        mailboxCache = snapshot.mailboxCache
        drafts = snapshot.drafts
    }

    public func triggerServerSync() async {
        if isSampleMode {
            lastSyncedAt = Date()
            return
        }
        isSyncing = true
        _ = try? await api.triggerSync()
        await refreshAll()
        isSyncing = false
    }

    public func handleScenePhase(_ phase: ScenePhase) {
        switch phase {
        case .active:
            if credentials != nil && !isSampleMode {
                Task {
                    await MXNotificationManager.shared.refreshStatus()
                    await refreshAll()
                    startSSEIfNeeded()
                }
            }
        case .background:
            Task {
                await sse.stop()
                sseStarted = false
            }
        default:
            break
        }
    }

    public func startSSEIfNeeded() {
        guard let creds = credentials, !creds.isSampleMode, !sseStarted else { return }
        sseStarted = true
        Task { [weak self] in
            guard let self else { return }
            await self.sse.start { [weak self] update in
                await self?.handleSSEUpdate(update)
            }
        }
    }

    func handleSSEUpdate(_ update: MxrStreamUpdate) async {
        switch update {
        case .connected:
            isSSEConnected = true
            isOffline = false
        case .resetRequired:
            await refreshAll()
        case .disconnected(let error):
            isSSEConnected = false
            if let api = error as? MxrAPIError {
                switch api {
                case .unauthorized, .protocolMismatch, .permissionRequired:
                    sseStarted = false
                default:
                    break
                }
            }
        case .event(_, let ev):
            if let live = ev.assistant {
                for listener in askListeners.values { listener.yield(live) }
            }
            if ev.event == "ServerStopping" {
                lastErrorBanner = "Server is restarting. Reconnecting."
            } else if ev.event == "NewMessages"
                || ev.event == "ModesChanged"
                || ev.event == "MailChanged"
                || ev.event == "ImportantBreakthrough"
                || ev.event == "SyncCompleted"
                || ev.event == "MessageUnsnoozed"
                || (ev.event == "OperationCompleted" && (ev.operation == "send_recovery" || ev.operation == "sync")) {
                if let mid = ev.message_id {
                    markRowLanded(mid)
                }
                await refreshAll()
            }
        }
    }

    public func askEvents() -> AsyncStream<MxrAskLiveEvent> {
        let (stream, continuation) = AsyncStream.makeStream(of: MxrAskLiveEvent.self, bufferingPolicy: .bufferingNewest(64))
        let id = UUID()
        askListeners[id] = continuation
        continuation.onTermination = { [weak self] _ in
            Task { @MainActor in self?.askListeners[id] = nil }
        }
        return stream
    }

    public func markRowLanded(_ id: String) {
        landedRowIDs.insert(id)
        Task {
            try? await Task.sleep(for: .milliseconds(700))
            landedRowIDs.remove(id)
        }
    }

    public func showToast(_ toast: UndoToastState) {
        if toast.canUndo { litRowID = nil }
        toastDismissTask?.cancel()
        activeToast = toast
        toastDismissTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(toast.duration))
            guard !Task.isCancelled else { return }
            if self?.activeToast?.id == toast.id {
                self?.activeToast = nil
            }
        }
    }

    public func dismissToast() {
        toastDismissTask?.cancel()
        activeToast = nil
    }

    public func markModeDone(mode: String, threadID: String, label: String) async {
        removeOptimistically(threadID: threadID, mode: mode)
        if isSampleMode {
            showToast(UndoToastState(message: "Done here: \(label)", glyphName: "checkmark") { [weak self] in
                self?.enterSampleMode()
            })
            return
        }
        guard let creds = credentials else { return }
        do {
            let res = try await api.markModeDone(mode: mode, threadIDs: [threadID])
            let mid = res.mutation_id
            showToast(UndoToastState(message: "Done here: \(label)", glyphName: "checkmark", canUndo: mid != nil) { [weak self] in
                guard let self, let mid else { return }
                _ = try? await self.api.undoMutation(mutationID: mid)
                await self.refreshAll()
            })
            Task { await self.refreshSecondaryModes() }
        } catch {
            let payload = (try? String(data: JSONEncoder().encode(["mode": mode, "thread_id": threadID]), encoding: .utf8)) ?? "{}"
            await cache.enqueueAction(PendingActionRecord(namespace: creds.cacheNamespace, kind: "mode_done", payloadJSON: payload))
            pendingOutboxCount = await cache.listPendingActions(namespace: creds.cacheNamespace).count
            showToast(UndoToastState(message: "Queued offline: Done here", glyphName: "clock", canUndo: false))
        }
    }

    public func completeTodo(_ todo: MxrTodoItem) async {
        removeTodoOptimistically(id: todo.id)
        if isSampleMode {
            showToast(UndoToastState(message: "Done: \(todo.title)", glyphName: "checkmark") { [weak self] in
                self?.enterSampleMode()
            })
            return
        }
        guard let creds = credentials else { return }
        do {
            _ = try await api.setTodoState(todoIDs: [todo.id], action: "done")
            showToast(UndoToastState(message: "Done: \(todo.title)", glyphName: "checkmark") { [weak self] in
                guard let self else { return }
                _ = try? await self.api.setTodoState(todoIDs: [todo.id], action: "undo")
                await self.refreshAll()
            })
            Task { await self.refreshAll() }
        } catch {
            let payload = (try? String(data: JSONEncoder().encode(["todo_id": todo.id, "action": "done"]), encoding: .utf8)) ?? "{}"
            await cache.enqueueAction(PendingActionRecord(namespace: creds.cacheNamespace, kind: "todo_state", payloadJSON: payload))
            pendingOutboxCount = await cache.listPendingActions(namespace: creds.cacheNamespace).count
            showToast(UndoToastState(message: "Queued offline: \(todo.title)", glyphName: "clock", canUndo: false))
        }
    }

    public func archiveMessages(_ messageIDs: [String], threadID: String, label: String) async {
        removeOptimistically(threadID: threadID, messageIDs: messageIDs, mode: "inbox")
        if isSampleMode {
            showToast(UndoToastState(message: "Done here: \(label)", glyphName: "checkmark") { [weak self] in
                self?.enterSampleMode()
            })
            return
        }
        guard let creds = credentials else { return }
        do {
            let res = try await api.mutateArchive(messageIDs: messageIDs)
            let mid = res.result?.mutation_id
            showToast(UndoToastState(message: "Done here: \(label)", glyphName: "checkmark", canUndo: mid != nil) { [weak self] in
                guard let self, let mid else { return }
                _ = try? await self.api.undoMutation(mutationID: mid)
                await self.refreshAll()
            })
            Task { [weak self] in
                await self?.refreshUpdatesOnly()
            }
        } catch {
            let payload = (try? String(data: JSONEncoder().encode(messageIDs), encoding: .utf8)) ?? "[]"
            await cache.enqueueAction(PendingActionRecord(namespace: creds.cacheNamespace, kind: "archive", payloadJSON: payload))
            pendingOutboxCount = await cache.listPendingActions(namespace: creds.cacheNamespace).count
            showToast(UndoToastState(message: "Queued offline: archive", glyphName: "clock", canUndo: false))
        }
    }

    @discardableResult
    public func toggleRead(messageIDs: [String], read: Bool, threadID: String? = nil) async -> Bool {
        guard hasCapability("mail_triage"), !messageIDs.isEmpty else { return false }
        let workspace = credentials?.cacheNamespace
        var mutationID: String?
        if !isSampleMode {
            let response = try? await api.mutateRead(messageIDs: messageIDs, read: read)
            guard credentials?.cacheNamespace == workspace else { return false }
            guard response?.ok == true else {
                showToast(UndoToastState(message: read ? "Couldn’t mark as read." : "Couldn’t mark as unread.", glyphName: MXGlyph.warning.systemName, canUndo: false))
                return false
            }
            mutationID = response?.result?.mutation_id
        }
        if let threadID { setThreadReadLocally(threadID, read: read) }
        showToast(UndoToastState(message: read ? "Marked read" : "Marked unread", glyphName: "envelope.open", canUndo: mutationID != nil) { [weak self, mutationID] in
            guard let self, let mutationID, self.credentials?.cacheNamespace == workspace else { return }
            _ = try? await self.api.undoMutation(mutationID: mutationID)
            await self.refreshAll()
        })
        if !isSampleMode {
            Task { [weak self] in
                await self?.refreshSecondaryModes()
            }
        }
        return true
    }

    public func toggleStar(threadID: String, messageIDs: [String], starred: Bool) async -> Bool {
        guard hasCapability("mail_triage"), !messageIDs.isEmpty, pendingStars.insert(threadID).inserted else { return false }
        defer { pendingStars.remove(threadID) }
        if !isSampleMode {
            let workspace = credentials?.cacheNamespace
            let response = try? await api.mutateStar(messageIDs: messageIDs, starred: starred)
            guard credentials?.cacheNamespace == workspace else { return false }
            guard response?.ok == true else {
                showToast(UndoToastState(message: "Couldn’t update the star. Try again.", glyphName: MXGlyph.warning.systemName, canUndo: false))
                return false
            }
        }
        setThreadStarLocally(threadID, starredIDs: starred ? messageIDs : [])
        return true
    }

    public func trashMessages(_ messageIDs: [String], threadID: String, label: String) async {
        let prevNow = nowData
        let prevMessages = messagesData
        let prevUpdates = updatesData
        let prevReading = readingData
        let prevMailboxes = mailboxCache
        removeOptimistically(threadID: threadID, messageIDs: messageIDs, mode: "inbox")
        if isSampleMode {
            showToast(UndoToastState(message: "Moved to Trash: \(label)", glyphName: "trash") { [weak self] in
                self?.enterSampleMode()
            })
            return
        }
        do {
            let res = try await api.mutateTrash(messageIDs: messageIDs)
            let mid = res.result?.mutation_id
            showToast(UndoToastState(message: "Moved to Trash: \(label)", glyphName: "trash", canUndo: mid != nil) { [weak self] in
                guard let self, let mid else { return }
                _ = try? await self.api.undoMutation(mutationID: mid)
                await self.refreshAll()
            })
            Task { [weak self] in
                await self?.refreshUpdatesOnly()
            }
        } catch {
            nowData = prevNow
            messagesData = prevMessages
            updatesData = prevUpdates
            readingData = prevReading
            mailboxCache = prevMailboxes
            showToast(UndoToastState(message: "Could not move to Trash right now.", glyphName: "exclamationmark.triangle", canUndo: false))
        }
    }

    public func snooze(messageID: String, threadID: String, until: String, label: String) async {
        let prevNow = nowData
        let prevMessages = messagesData
        let prevUpdates = updatesData
        let prevReading = readingData
        let prevMailboxes = mailboxCache
        removeOptimistically(threadID: threadID, messageIDs: [messageID], mode: "inbox", singleMessageOnly: true)
        if isSampleMode {
            showToast(UndoToastState(message: "Snoozed until \(label)", glyphName: "clock") { [weak self] in
                self?.enterSampleMode()
            })
            return
        }
        do {
            try await api.snoozeMessage(messageID: messageID, until: until)
            showToast(UndoToastState(message: "Snoozed until \(label)", glyphName: "clock") { [weak self] in
                guard let self else { return }
                _ = try? await self.api.wakeSnoozed(messageID: messageID)
                await self.refreshAll()
            })
            Task { [weak self] in
                await self?.refreshUpdatesOnly()
            }
        } catch {
            nowData = prevNow
            messagesData = prevMessages
            updatesData = prevUpdates
            readingData = prevReading
            mailboxCache = prevMailboxes
            showToast(UndoToastState(message: "Could not snooze right now.", glyphName: "exclamationmark.triangle", canUndo: false))
        }
    }

    public func moveMessage(messageID: String, toMode: String, senderRule: Bool, label: String) async {
        if isSampleMode {
            if senderRule, let item = arrivalsData?.not_sure.first(where: { $0.message_id == messageID }) {
                sampleScreenedSenders.insert(item.sender_email.lowercased())
            }
            showToast(UndoToastState(message: "Moved to \(toMode.capitalized)", glyphName: "arrow.right") { [weak self] in
                self?.enterSampleMode()
            })
            return
        }
        do {
            let outcome = try await api.moveMessageToMode(messageID: messageID, mode: toMode, sender: senderRule)
            let cid = outcome.correction_id
            showToast(UndoToastState(message: outcome.copy.isEmpty ? "Moved \(label) to \(toMode)" : outcome.copy, glyphName: "arrow.right", canUndo: cid != nil) { [weak self] in
                guard let self, let cid else { return }
                _ = try? await self.api.undoMove(correctionID: cid)
                await self.refreshAll()
            })
            await refreshAll()
        } catch {
            showToast(UndoToastState(message: "Could not move this message.", glyphName: "exclamationmark.triangle", canUndo: false))
        }
    }

    public func togglePersonPinned(accountID: String, email: String, pinned: Bool, name: String) async {
        if isSampleMode {
            showToast(UndoToastState(
                message: pinned ? "Pinned \(name)" : "Unpinned \(name)",
                glyphName: "pin",
                canUndo: false
            ))
            return
        }
        do {
            try await api.setPersonPinned(accountID: accountID, email: email, pinned: pinned)
            showToast(UndoToastState(
                message: pinned ? "Pinned \(name)" : "Unpinned \(name)",
                glyphName: "pin",
                canUndo: true
            ) { [weak self] in
                guard let self else { return }
                try? await self.api.setPersonPinned(accountID: accountID, email: email, pinned: !pinned)
                await self.refreshAll()
            })
            await refreshAll()
        } catch {
            showToast(UndoToastState(message: "Could not update pin.", glyphName: "exclamationmark.triangle", canUndo: false))
        }
    }

    public func screenSender(accountID: String, senderEmail: String, disposition: String, label: String) async {
        let lowered = senderEmail.lowercased()
        screenerQueue.removeAll {
            $0.account_id == accountID && $0.sender_email.lowercased() == lowered
        }
        if isSampleMode {
            sampleScreenedSenders.insert(lowered)
            let verb = disposition == "deny" ? "Screened out" : "Updated"
            showToast(UndoToastState(message: "\(verb) \(label)", glyphName: "checkmark", canUndo: false))
            return
        }
        do {
            try await api.setScreenerDecision(accountID: accountID, senderEmail: senderEmail, disposition: disposition)
            let verb = disposition == "deny" ? "Screened out" : "Saved choice for"
            showToast(UndoToastState(message: "\(verb) \(label)", glyphName: "checkmark", canUndo: false))
            await refreshAll()
        } catch {
            showToast(UndoToastState(message: "Could not screen \(label).", glyphName: "exclamationmark.triangle", canUndo: false))
            await refreshAll()
        }
    }

    public func blockSender(accountID: String, senderEmail: String, label: String) async {
        if isSampleMode {
            sampleScreenedSenders.insert(senderEmail.lowercased())
            showToast(UndoToastState(message: "Blocked \(label)", glyphName: "hand.raised", canUndo: false))
            return
        }
        do {
            try await api.setScreenerDecision(accountID: accountID, senderEmail: senderEmail, disposition: "block")
            showToast(UndoToastState(message: "Blocked \(label)", glyphName: "hand.raised", canUndo: false))
            await refreshAll()
        } catch {
            showToast(UndoToastState(message: "Could not block sender.", glyphName: "exclamationmark.triangle", canUndo: false))
        }
    }

    public func editTodoField(todoID: String, field: String, value: String) async -> Bool {
        if isSampleMode {
            showToast(UndoToastState(message: "Saved change", glyphName: "checkmark", canUndo: false))
            return true
        }
        do {
            _ = try await api.editTodo(todoID: todoID, field: field, value: value)
            showToast(UndoToastState(message: "Saved change", glyphName: "checkmark", canUndo: false))
            await refreshAll()
            return true
        } catch {
            showToast(UndoToastState(message: "Could not save change.", glyphName: "exclamationmark.triangle", canUndo: false))
            return false
        }
    }

    public func syncPushRegistration() async {
        guard isConnected, !isSampleMode else { return }
        await MXNotificationManager.shared.syncPushRegistration(with: api, isSampleMode: isSampleMode)
    }

    public func syncPushPreferences() async {
        guard isConnected, !isSampleMode else { return }
        await MXNotificationManager.shared.syncPushPreferences(with: api, isSampleMode: isSampleMode)
    }

    public func modifyLabels(messageIDs: [String], add: [String], remove: [String], summary: String) async {
        if isSampleMode {
            showToast(UndoToastState(message: summary, glyphName: "tag", canUndo: false))
            return
        }
        do {
            let res = try await api.modifyLabels(messageIDs: messageIDs, add: add, remove: remove)
            let mid = res.result?.mutation_id
            showToast(UndoToastState(message: summary, glyphName: "tag", canUndo: mid != nil) { [weak self] in
                guard let self, let mid else { return }
                _ = try? await self.api.undoMutation(mutationID: mid)
                await self.refreshAll()
            })
            await refreshSecondaryModes()
        } catch {
            showToast(UndoToastState(message: "Could not update labels.", glyphName: "exclamationmark.triangle", canUndo: false))
        }
    }

    public func saveSearch(name: String, query: String, mode: String) async -> Bool {
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedQuery = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedName.isEmpty, !trimmedQuery.isEmpty else { return false }
        if isSampleMode {
            let item = MxrSavedSearch(name: trimmedName, query: trimmedQuery, unread_count: nil)
            if !savedSearches.contains(where: { $0.name.caseInsensitiveCompare(trimmedName) == .orderedSame }) {
                savedSearches.insert(item, at: 0)
            }
            showToast(UndoToastState(message: "Saved search: \(trimmedName)", glyphName: "bookmark", canUndo: false))
            return true
        }
        do {
            if let created = try await api.createSavedSearch(name: trimmedName, query: trimmedQuery, searchMode: mode) {
                savedSearches.insert(created, at: 0)
            } else if let fresh = try? await api.fetchSavedSearches() {
                savedSearches = fresh
            }
            showToast(UndoToastState(message: "Saved search: \(trimmedName)", glyphName: "bookmark", canUndo: false))
            return true
        } catch {
            showToast(UndoToastState(message: "Could not save search.", glyphName: "exclamationmark.triangle", canUndo: false))
            return false
        }
    }

    public func flushOutbox() async {
        guard let creds = credentials, !creds.isSampleMode else { return }
        let items = await cache.listPendingActions(namespace: creds.cacheNamespace)
        for item in items {
            var ok = false
            switch item.kind {
            case "mode_done":
                if let data = item.payloadJSON.data(using: .utf8),
                   let map = try? JSONDecoder().decode([String: String].self, from: data),
                   let mode = map["mode"], let tid = map["thread_id"] {
                    ok = (try? await api.markModeDone(mode: mode, threadIDs: [tid])) != nil
                }
            case "todo_state":
                if let data = item.payloadJSON.data(using: .utf8),
                   let map = try? JSONDecoder().decode([String: String].self, from: data),
                   let tid = map["todo_id"], let act = map["action"] {
                    ok = (try? await api.setTodoState(todoIDs: [tid], action: act)) != nil
                }
            case "archive":
                if let data = item.payloadJSON.data(using: .utf8),
                   let ids = try? JSONDecoder().decode([String].self, from: data) {
                    ok = (try? await api.mutateArchive(messageIDs: ids)) != nil
                }
            default:
                ok = true
            }
            if ok {
                await cache.removePendingAction(id: item.id)
            }
        }
        pendingOutboxCount = await cache.listPendingActions(namespace: creds.cacheNamespace).count
    }

    public var pendingRemovedUpdateLineIDs: Set<String> = []

    public func refreshUpdatesOnly() async {
        guard let creds = credentials, !creds.isSampleMode else { return }
        let scope = selectedAccountID
        if let upds = try? await api.fetchUpdates(accountID: scope) {
            guard selectedAccountID == scope else { return }
            let filtered = filterPendingRemovedUpdates(upds)
            updatesData = filtered
            await cache.saveSnapshot(filtered, key: "updates", namespace: creds.cacheNamespace)
        }
    }

    private func filterPendingRemovedUpdates(_ digest: MxrUpdatesDigestData) -> MxrUpdatesDigestData {
        guard !pendingRemovedUpdateLineIDs.isEmpty else { return digest }
        let hidden = pendingRemovedUpdateLineIDs
        let nextNeeds = digest.needs_a_look.filter { !hidden.contains($0.id) }
        let nextChanged = digest.changed.filter { !hidden.contains($0.id) }
        let nextRoutine = digest.routine.filter { !hidden.contains($0.id) }
        let all = nextNeeds + nextChanged + nextRoutine
        let nextMsgCount = UInt32(all.reduce(0) { $0 + Int($1.count) })
        let nextSrcCount = UInt32(Set(all.filter { $0.tracker?.kind != "parcel" }.map { "\($0.account_id)|\($0.source_key)" }).count)
        return MxrUpdatesDigestData(
            generated_at: digest.generated_at,
            header: digest.header,
            cut: digest.cut,
            headline: digest.headline,
            message_count: nextMsgCount,
            source_count: nextSrcCount,
            needs_a_look: nextNeeds,
            changed: nextChanged,
            routine: nextRoutine,
            since: digest.since,
            hidden_line: digest.hidden_line,
            expired_line: digest.expired_line,
            expired_count: digest.expired_count,
            let_go_line: digest.let_go_line,
            selection_token: digest.selection_token,
            empty_state: digest.empty_state
        )
    }

    public func setUpdateLineUnreadOptimistically(lineID: String, unread: Bool) {
        guard let digest = updatesData else { return }
        let transform: (MxrUpdateLine) -> MxrUpdateLine = { line in
            guard line.id == lineID else { return line }
            return MxrUpdateLine(
                id: line.id,
                section: line.section,
                account_id: line.account_id,
                source_key: line.source_key,
                source_name: line.source_name,
                sender_email: line.sender_email,
                fact: line.fact,
                code: line.code,
                signal: line.signal,
                count: line.count,
                message_ids: line.message_ids,
                thread_ids: line.thread_ids,
                latest_message_id: line.latest_message_id,
                latest_thread_id: line.latest_thread_id,
                latest_at: line.latest_at,
                time_label: line.time_label,
                unread: unread,
                seen_revision: line.seen_revision,
                tracker: line.tracker,
                why: line.why,
                setting: line.setting
            )
        }
        updatesData = MxrUpdatesDigestData(
            generated_at: digest.generated_at,
            header: digest.header,
            cut: digest.cut,
            headline: digest.headline,
            message_count: digest.message_count,
            source_count: digest.source_count,
            needs_a_look: digest.needs_a_look.map(transform),
            changed: digest.changed.map(transform),
            routine: digest.routine.map(transform),
            since: digest.since,
            hidden_line: digest.hidden_line,
            expired_line: digest.expired_line,
            expired_count: digest.expired_count,
            let_go_line: digest.let_go_line,
            selection_token: digest.selection_token,
            empty_state: digest.empty_state
        )
    }

    public func pruneUpdatesOptimistically(threadID: String, messageIDs: [String], singleMessageOnly: Bool = false) {
        guard let digest = updatesData else { return }
        let msgSet = Set(messageIDs)
        let pruneList: ([MxrUpdateLine]) -> [MxrUpdateLine] = { lines in
            lines.compactMap { line in
                let matchesThread = !threadID.isEmpty && (line.thread_ids.contains(threadID) || line.latest_thread_id == threadID)
                let matchesMsg = !msgSet.isEmpty && (line.message_ids.contains(where: { msgSet.contains($0) }) || (line.latest_message_id.map { msgSet.contains($0) } ?? false))
                guard matchesThread || matchesMsg else { return line }
                let remainingMessages = line.message_ids.filter { !msgSet.contains($0) }
                let removeThread = !singleMessageOnly || remainingMessages.isEmpty
                let remainingThreads = removeThread ? line.thread_ids.filter { $0 != threadID } : line.thread_ids
                let removedCount: UInt32
                if !line.message_ids.isEmpty {
                    removedCount = UInt32(max(line.message_ids.count - remainingMessages.count, removeThread && matchesThread ? 1 : 0))
                } else {
                    removedCount = 1
                }
                let nextCount = line.count > removedCount ? line.count - removedCount : 0
                if nextCount == 0 || (remainingThreads.isEmpty && remainingMessages.isEmpty) {
                    return nil
                }
                let nextLatestMessage = remainingMessages.first ?? line.latest_message_id
                let nextLatestThread: String?
                if !removeThread {
                    nextLatestThread = line.latest_thread_id
                } else {
                    nextLatestThread = remainingThreads.first ?? (line.latest_thread_id == threadID ? nil : line.latest_thread_id)
                }
                return MxrUpdateLine(
                    id: line.id,
                    section: line.section,
                    account_id: line.account_id,
                    source_key: line.source_key,
                    source_name: line.source_name,
                    sender_email: line.sender_email,
                    fact: line.fact,
                    code: line.code,
                    signal: line.signal,
                    count: nextCount,
                    message_ids: remainingMessages,
                    thread_ids: remainingThreads,
                    latest_message_id: nextLatestMessage,
                    latest_thread_id: nextLatestThread,
                    latest_at: line.latest_at,
                    time_label: line.time_label,
                    unread: line.unread,
                    seen_revision: line.seen_revision,
                    tracker: line.tracker,
                    why: line.why,
                    setting: line.setting
                )
            }
        }
        let nextNeeds = pruneList(digest.needs_a_look)
        let nextChanged = pruneList(digest.changed)
        let nextRoutine = pruneList(digest.routine)
        let remainingAll = nextNeeds + nextChanged + nextRoutine
        let nextMsgCount = remainingAll.reduce(UInt32(0)) { $0 + $1.count }
        let nextSrcCount = UInt32(Set(remainingAll.filter { $0.tracker == nil }.map { "\($0.account_id)::\($0.source_key)" }).count)
        updatesData = MxrUpdatesDigestData(
            generated_at: digest.generated_at,
            header: digest.header,
            cut: digest.cut,
            headline: digest.headline,
            message_count: nextMsgCount,
            source_count: nextSrcCount,
            needs_a_look: nextNeeds,
            changed: nextChanged,
            routine: nextRoutine,
            since: digest.since,
            hidden_line: digest.hidden_line,
            expired_line: digest.expired_line,
            expired_count: digest.expired_count,
            let_go_line: digest.let_go_line,
            selection_token: digest.selection_token,
            empty_state: digest.empty_state
        )
    }

    private func removeOptimistically(
        threadID: String,
        messageIDs: [String] = [],
        mode: String,
        singleMessageOnly: Bool = false
    ) {
        if mode == "inbox" {
            pruneUpdatesOptimistically(threadID: threadID, messageIDs: messageIDs, singleMessageOnly: singleMessageOnly)
            if let reading = readingData {
                let nextBands = reading.bands.compactMap { group -> MxrReadingBandGroup? in
                    let kept = group.items.filter { $0.thread_id != threadID }
                    return kept.isEmpty ? nil : MxrReadingBandGroup(band: group.band, label: group.label, note: group.note, items: kept)
                }
                let nextLater = reading.later.filter { $0.thread_id != threadID }
                readingData = MxrReadingEditionData(
                    generated_at: reading.generated_at,
                    header: reading.header,
                    bands: nextBands,
                    later: nextLater,
                    later_count: UInt32(nextLater.count),
                    pace_wpm: reading.pace_wpm,
                    empty: reading.empty
                )
            }
        }
        if let now = nowData {
            let filteredPeople = now.people.rows.filter { $0.row.thread_id != threadID }
            nowData = MxrNowData(
                generated_at: now.generated_at,
                header: now.header,
                headline: now.headline,
                people: MxrNowPeopleData(
                    rows: filteredPeople,
                    total: UInt32(filteredPeople.count),
                    split: now.people.split,
                    more_line: now.people.more_line,
                    overload_line: now.people.overload_line
                ),
                due_soon: now.due_soon,
                updates: now.updates,
                reading: now.reading?.thread_id == threadID ? nil : now.reading,
                not_now: now.not_now,
                item_count: UInt32(filteredPeople.count + now.due_soon.todos.count + now.breakthroughs.filter { $0.thread_id != threadID }.count),
                empty_state: now.empty_state,
                next_at: now.next_at,
                coming_up: now.coming_up,
                breakthroughs: now.breakthroughs.filter { $0.thread_id != threadID },
                unaccounted: now.unaccounted
            )
        }
        if let msgs = messagesData {
            messagesData = MxrMessagesData(
                generated_at: msgs.generated_at,
                header: msgs.header,
                your_turn: msgs.your_turn.filter { $0.primaryThreadID != threadID },
                your_turn_split: msgs.your_turn_split,
                pinned: msgs.pinned.filter { $0.primaryThreadID != threadID },
                recent: msgs.recent.filter { $0.primaryThreadID != threadID },
                quiet: msgs.quiet.filter { $0.primaryThreadID != threadID },
                recent_total: msgs.recent_total,
                quiet_total: msgs.quiet_total,
                matched: msgs.matched,
                row_count: msgs.row_count,
                thread_count: msgs.thread_count,
                empty_state: msgs.empty_state,
                merge_suggestion_count: msgs.merge_suggestion_count
            )
        }
        removeThreadsFromMailboxes([threadID])
    }

    private func removeTodoOptimistically(id: String) {
        if let todos = todosData {
            todosData = MxrTodoRunwayData(
                generated_at: todos.generated_at,
                header: todos.header,
                headline: todos.headline,
                empty_state: todos.empty_state,
                now: todos.now.filter { $0.id != id },
                coming_up: todos.coming_up.map { MxrTodoWeek(week_start: $0.week_start, label: $0.label, todos: $0.todos.filter { $0.id != id }) },
                later: todos.later.filter { $0.id != id },
                whenever: todos.whenever.filter { $0.id != id },
                done_this_week: todos.done_this_week,
                catchup_count: todos.catchup_count,
                expired_since_last_looked: todos.expired_since_last_looked
            )
        }
        if let now = nowData {
            let filtered = now.due_soon.todos.filter { $0.todo.id != id }
            nowData = MxrNowData(
                generated_at: now.generated_at,
                header: now.header,
                headline: now.headline,
                people: now.people,
                due_soon: MxrNowDueData(todos: filtered, total: UInt32(filtered.count), more_line: now.due_soon.more_line),
                updates: now.updates,
                reading: now.reading,
                not_now: now.not_now,
                item_count: UInt32(now.people.rows.count + filtered.count + now.breakthroughs.count),
                empty_state: now.empty_state,
                next_at: now.next_at,
                coming_up: now.coming_up,
                breakthroughs: now.breakthroughs,
                unaccounted: now.unaccounted
            )
        }
    }

    public func dismissBreakthrough(_ item: MxrNowBreakthrough) async {
        if let now = nowData {
            let remaining = now.breakthroughs.filter {
                $0.message_id != item.message_id && $0.thread_id != item.thread_id
            }
            let nextTotal = now.breakthrough_total > 0 ? now.breakthrough_total - 1 : UInt32(remaining.count)
            nowData = MxrNowData(
                generated_at: now.generated_at,
                header: now.header,
                headline: now.headline,
                people: now.people,
                due_soon: now.due_soon,
                updates: now.updates,
                reading: now.reading,
                not_now: now.not_now,
                item_count: UInt32(now.people.rows.count + now.due_soon.todos.count + remaining.count),
                empty_state: now.empty_state,
                next_at: now.next_at,
                coming_up: now.coming_up,
                breakthroughs: remaining,
                breakthrough_total: max(nextTotal, UInt32(remaining.count)),
                unaccounted: now.unaccounted
            )
        }
        guard !isSampleMode else { return }
        try? await api.dismissImportance(messageIDs: [item.message_id], threadIDs: [item.thread_id])
        if let fresh = try? await api.fetchNow(accountID: selectedAccountID) {
            nowData = fresh
        }
    }

    private func handleAPIError(_ err: MxrAPIError) {
        switch err {
        case .unreachable:
            isOffline = true
            lastErrorBanner = nil
        case .unauthorized(let msg):
            isOffline = false
            lastErrorBanner = msg
        case .protocolMismatch(_, let minReq):
            isOffline = false
            lastErrorBanner = "This server runs an older mxr. Update it to protocol \(minReq) or later."
        default:
            lastErrorBanner = err.localizedDescription
        }
    }
}
