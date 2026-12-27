import MxrCore
import SwiftUI

public struct InvitesView: View {
    private enum CalendarTab: String, CaseIterable, Identifiable {
        case calendar = "Calendar"
        case invites = "Invites"
        var id: String { rawValue }
    }

    private enum CalendarItemSource: String {
        case caldav = "CalDAV"
        case invite = "Invite"
        case detected = "From mail"
    }

    private struct UnifiedCalendarItem: Identifiable {
        let id: String
        let source: CalendarItemSource
        let title: String
        let whenText: String?
        let detailText: String
        let statusLabel: String?
        let isCancelled: Bool
        let dayKeys: [String]
        let sortTimestamp: Int64
        let threadID: String?
        let exportMessageID: String?
        let invite: MxrInvite?
    }

    private struct PendingReply: Identifiable {
        let invite: MxrInvite
        let action: MxrInviteAction
        let preview: MxrInviteReplyPreview
        var id: String { "\(invite.id)-\(action.rawValue)" }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let onNavigate: (AppRoute) -> Void

    @State private var selectedTab: CalendarTab = .calendar
    @State private var displayMonth: Date = Calendar.current.startOfDay(for: Date())
    @State private var selectedDayKey: String? = InvitesView.localDayKey(for: Date())
    @State private var invites: [MxrInvite]?
    @State private var events: [MxrCalendarEvent]?
    @State private var caldav: MxrCalDavEventsResponse?
    @State private var loadError: String?
    @State private var eventsError: String?
    @State private var caldavError: String?
    @State private var isLoading = false
    @State private var previewingID: String?
    @State private var exportingMessageID: String?
    @State private var exportedIcs: MailURLItem?
    @State private var exportedIcsTempDir: URL?
    @State private var pending: PendingReply?
    @State private var isSending = false
    @State private var permission: MxrPermissionRequired?

    public init(onNavigate: @escaping (AppRoute) -> Void) {
        self.onNavigate = onNavigate
    }

    private var extraEvents: [MxrCalendarEvent] {
        let inviteMessageIDs = Set((invites ?? []).map(\.message_id))
        return (events ?? []).filter { !inviteMessageIDs.contains($0.message_id) }
    }

    private var unifiedItems: [UnifiedCalendarItem] {
        var items: [UnifiedCalendarItem] = []
        let caldavList = caldav?.events ?? []
        let caldavHrefKeys = Set(caldavList.compactMap { ev -> String? in
            guard !ev.href.isEmpty else { return nil }
            let rec = (ev.recurrence_id ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            return "\(ev.href)\u{0}\(rec)"
        })
        let caldavUidKeys = Set(caldavList.compactMap { ev -> String? in
            guard !ev.uid.isEmpty else { return nil }
            let rec = (ev.recurrence_id ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            return "\(ev.uid.lowercased())\u{0}\(rec)"
        })

        for ev in caldavList {
            let cancelled = ev.status?.uppercased() == "CANCELLED"
            let when = Self.caldavWhenText(ev)
            let details = [when, ev.location, ev.organizer]
                .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
                .filter { !$0.isEmpty }
                .joined(separator: " · ")
            items.append(UnifiedCalendarItem(
                id: "caldav-\(ev.id)",
                source: .caldav,
                title: ev.title.isEmpty ? "(no title)" : ev.title,
                whenText: when,
                detailText: details,
                statusLabel: cancelled ? "Cancelled" : "CalDAV",
                isCancelled: cancelled,
                dayKeys: Self.dayKeysForSeconds(ev.starts_at_utc, end: ev.ends_at_utc, allDay: ev.all_day),
                sortTimestamp: ev.starts_at_utc ?? Int64.max,
                threadID: nil,
                exportMessageID: nil,
                invite: nil
            ))
        }

        for invite in invites ?? [] {
            let meta = invite.metadata
            if let uid = meta.uid, !uid.isEmpty {
                let rec = (meta.recurrence_id ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                if caldavUidKeys.contains("\(uid.lowercased())\u{0}\(rec)") {
                    continue
                }
            }
            let parsedStart = (meta.starts_at_utc ?? meta.starts_at).flatMap { MxrJSON.parseDate($0) }
            let parsedEnd = (meta.ends_at_utc ?? meta.ends_at).flatMap { MxrJSON.parseDate($0) }
            let dayKeys = Self.dayKeysForDates(start: parsedStart, end: parsedEnd, allDay: meta.all_day)
            items.append(UnifiedCalendarItem(
                id: "invite-\(invite.id)",
                source: .invite,
                title: meta.title,
                whenText: meta.whenText,
                detailText: meta.detailLine,
                statusLabel: meta.trailLabel,
                isCancelled: meta.isCancelled,
                dayKeys: dayKeys,
                sortTimestamp: parsedStart.map { Int64($0.timeIntervalSince1970) } ?? Int64.max,
                threadID: invite.thread_id,
                exportMessageID: invite.message_id,
                invite: invite
            ))
        }

        for event in extraEvents {
            if let href = event.caldav_href, !href.isEmpty, caldavHrefKeys.contains("\(href)\u{0}") {
                continue
            }
            if !event.uid.isEmpty, caldavUidKeys.contains("\(event.uid.lowercased())\u{0}") {
                continue
            }
            let isCancelled = event.stage == "cancelled"
            let when = Self.eventWhenText(event)
            let details = [
                Self.eventKindLabel(event.event_kind),
                when,
                event.location_or_url,
                event.organizer,
                event.confirmation_ref.map { "Ref \($0)" }
            ]
                .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
                .filter { !$0.isEmpty }
                .joined(separator: " · ")
            items.append(UnifiedCalendarItem(
                id: "event-\(event.id)",
                source: .detected,
                title: event.title.isEmpty ? "(no title)" : event.title,
                whenText: when,
                detailText: details,
                statusLabel: Self.eventStageLabel(event.stage),
                isCancelled: isCancelled,
                dayKeys: Self.dayKeysForSeconds(event.starts_at_utc, end: event.ends_at_utc, allDay: event.all_day),
                sortTimestamp: event.starts_at_utc ?? Int64.max,
                threadID: event.thread_id,
                exportMessageID: event.starts_at_utc != nil ? event.message_id : nil,
                invite: nil
            ))
        }

        return items.sorted { lhs, rhs in
            if lhs.sortTimestamp != rhs.sortTimestamp {
                return lhs.sortTimestamp < rhs.sortTimestamp
            }
            return lhs.title.localizedCaseInsensitiveCompare(rhs.title) == .orderedAscending
        }
    }

    private var itemsByDayKey: [String: [UnifiedCalendarItem]] {
        var grouped: [String: [UnifiedCalendarItem]] = [:]
        for item in unifiedItems {
            for key in item.dayKeys {
                grouped[key, default: []].append(item)
            }
        }
        return grouped
    }

    private var monthTaskKey: String {
        let comps = Self.mondayCalendar.dateComponents([.year, .month], from: displayMonth)
        return "\(store.selectedAccountID ?? "all")-\(comps.year ?? 0)-\(comps.month ?? 0)"
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                SystemIntro("Connected calendar events, mail invites, and dated events found in your mail.")
                if store.isSampleMode {
                    SystemSampleNotice()
                } else {
                    Picker("View", selection: $selectedTab) {
                        ForEach(CalendarTab.allCases) { tab in
                            Text(tab.rawValue).tag(tab)
                        }
                    }
                    .pickerStyle(.segmented)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.bottom, MXSpace.m)
                    .accessibilityIdentifier("calendar.viewPicker")

                    MXSkeletonList(
                        isLoading: invites == nil && events == nil && caldav == nil && loadError == nil && eventsError == nil && caldavError == nil,
                        rowCount: 6,
                        hasLead: true
                    ) {
                        if selectedTab == .calendar {
                            calendarContent
                        } else {
                            content
                        }
                    }
                }
            }
            .padding(.bottom, MXSpace.xxl)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle("Calendar")
        .mxOfflineBanner(store.offlineBannerMessage)
        .refreshable { await load() }
        .task(id: store.selectedAccountID) { await load() }
        .task(id: monthTaskKey) { await loadCalDavForMonth() }
        .sheet(item: $pending) { reply in
            InviteReplyProofSheet(
                title: reply.invite.metadata.title,
                action: reply.action,
                preview: reply.preview,
                isSending: isSending,
                onSend: { Task { await commit(reply) } },
                onCancel: { pending = nil }
            )
        }
        .sheet(item: $exportedIcs, onDismiss: { cleanupExportedIcs() }) { item in
            MailShareSheet(items: [item.url])
        }
        .permissionSheet($permission)
    }

    @ViewBuilder
    private var calendarContent: some View {
        if let caldavError {
            Text("Could not load connected calendar. \(caldavError)")
                .mxFont(.meta)
                .foregroundStyle(theme.danger)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.bottom, MXSpace.s)
        }
        if let loadError {
            Text("Could not load mail invites. \(loadError)")
                .mxFont(.meta)
                .foregroundStyle(theme.danger)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.bottom, MXSpace.s)
        }
        if let eventsError {
            Text("Could not load detected mail events. \(eventsError)")
                .mxFont(.meta)
                .foregroundStyle(theme.danger)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.bottom, MXSpace.s)
        }
        if let host = caldav?.host, caldav?.connected == true {
            Text("Connected to \(host)")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .padding(.horizontal, MXSpace.pageX)
                .padding(.bottom, MXSpace.s)
        }

        monthGridSection
            .padding(.horizontal, MXSpace.pageX)
            .padding(.bottom, MXSpace.l)

        MXHairline()

        let dayItems = selectedDayKey.flatMap { itemsByDayKey[$0] } ?? []
        let shownItems = selectedDayKey != nil ? dayItems : unifiedItems
        HStack {
            Text(selectedDayKey.map { "Events on \($0)" } ?? "All events (\(unifiedItems.count))")
                .mxFont(.meta, weight: 600)
                .foregroundStyle(theme.text3)
                .accessibilityAddTraits(.isHeader)
            Spacer()
            if selectedDayKey != nil {
                Button("Show all") {
                    selectedDayKey = nil
                }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.m)
        .padding(.bottom, MXSpace.xs)

        if shownItems.isEmpty {
            MXEmptyState(
                title: selectedDayKey != nil ? "Nothing on this day" : "No calendar events",
                next: selectedDayKey != nil
                    ? "Tap another day on the grid or show all events."
                    : "Connected calendar events, invites, and dated bookings appear here."
            )
        } else {
            MXHairline()
            ForEach(shownItems) { item in
                unifiedRow(item)
                MXHairline()
            }
        }
    }

    private var monthGridSection: some View {
        let cal = Self.mondayCalendar
        let days = Self.monthGridDates(for: displayMonth, calendar: cal)
        let displayedMonth = cal.component(.month, from: displayMonth)
        let todayKey = Self.localDayKey(for: Date())
        let columns = Array(repeating: GridItem(.flexible(), spacing: MXSpace.xs), count: 7)
        let weekdayHeaders = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]

        return VStack(alignment: .leading, spacing: MXSpace.s) {
            HStack {
                Text(Self.monthTitleFormatter.string(from: displayMonth))
                    .mxFont(.bodyStrong)
                    .foregroundStyle(theme.text1)
                Spacer()
                Button("Prev") {
                    if let prev = cal.date(byAdding: .month, value: -1, to: displayMonth) {
                        displayMonth = prev
                    }
                }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
                Button("Today") {
                    let today = Date()
                    displayMonth = cal.startOfDay(for: today)
                    selectedDayKey = Self.localDayKey(for: today)
                }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
                Button("Next") {
                    if let next = cal.date(byAdding: .month, value: 1, to: displayMonth) {
                        displayMonth = next
                    }
                }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
            }

            LazyVGrid(columns: columns, spacing: MXSpace.xs) {
                ForEach(weekdayHeaders, id: \.self) { label in
                    Text(label)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                        .frame(maxWidth: .infinity)
                }
                ForEach(days, id: \.self) { day in
                    let key = Self.localDayKey(for: day)
                    let inMonth = cal.component(.month, from: day) == displayedMonth
                    let isSelected = selectedDayKey == key
                    let isToday = key == todayKey
                    let count = itemsByDayKey[key]?.count ?? 0
                    Button {
                        selectedDayKey = key
                    } label: {
                        VStack(spacing: 2) {
                            Text("\(cal.component(.day, from: day))")
                                .mxFont(.meta, weight: isToday || isSelected ? 600 : 400)
                                .foregroundStyle(
                                    isSelected
                                        ? theme.onSignal
                                        : (inMonth ? theme.text1 : theme.text3)
                                )
                            Circle()
                                .fill(
                                    count > 0
                                        ? (isSelected ? theme.onSignal : theme.signal)
                                        : Color.clear
                                )
                                .frame(width: 5, height: 5)
                        }
                        .frame(maxWidth: .infinity, minHeight: 38)
                        .background(
                            RoundedRectangle(cornerRadius: 8)
                                .fill(isSelected ? theme.signal : (isToday ? theme.signalSoft : Color.clear))
                        )
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(key), \(count) events")
                }
            }
        }
    }

    private func unifiedRow(_ item: UnifiedCalendarItem) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            HStack(alignment: .top, spacing: MXSpace.leadGap) {
                MXIcon(item.source == .invite ? .invite : .calendar, size: .row)
                    .foregroundStyle(item.isCancelled ? theme.text3 : theme.signal)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    Text(item.title)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(item.isCancelled ? theme.text2 : theme.text1)
                        .strikethrough(item.isCancelled)
                        .lineLimit(2)
                    if !item.detailText.isEmpty {
                        Text(item.detailText)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                Spacer(minLength: MXSpace.s)
                Text(item.statusLabel ?? item.source.rawValue)
                    .mxFont(.meta, weight: 600)
                    .foregroundStyle(item.isCancelled ? theme.danger : theme.text2)
            }
            .accessibilityElement(children: .combine)
            if item.threadID != nil || item.exportMessageID != nil {
                HStack(spacing: MXSpace.m) {
                    if let threadID = item.threadID {
                        Button {
                            onNavigate(.thread(threadID: threadID))
                        } label: {
                            HStack(spacing: MXSpace.xs) {
                                MXIcon(.read, size: .meta)
                                    .accessibilityHidden(true)
                                Text("Open email")
                            }
                        }
                        .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    }
                    if let messageID = item.exportMessageID {
                        Button {
                            Task { await exportIcs(messageID: messageID) }
                        } label: {
                            HStack(spacing: MXSpace.xs) {
                                if exportingMessageID == messageID {
                                    ProgressView().tint(theme.text2)
                                } else {
                                    MXIcon(.share, size: .meta)
                                        .accessibilityHidden(true)
                                }
                                Text("Export .ics")
                            }
                        }
                        .buttonStyle(MXQuietButtonStyle(tone: .signal))
                        .disabled(exportingMessageID != nil)
                    }
                }
                .padding(.leading, 28 + MXSpace.leadGap - MXSpace.s)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.m)
        .accessibilityIdentifier("calendar.row.\(item.id)")
    }

    @ViewBuilder
    private var content: some View {
        if let invites {
            if let loadError {
                Text("Could not refresh invites. \(loadError)")
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.bottom, MXSpace.s)
            }
            if invites.isEmpty && extraEvents.isEmpty && eventsError == nil {
                MXEmptyState(
                    title: "No calendar invites",
                    next: "Invites and dated bookings in synced mail show up here, ready to accept, decline, or export."
                )
            } else {
                if !invites.isEmpty {
                    MXHairline()
                    ForEach(invites) { invite in
                        row(invite)
                        MXHairline()
                    }
                }
                if !extraEvents.isEmpty || eventsError != nil {
                    Text("Detected events")
                        .mxFont(.meta, weight: 600)
                        .foregroundStyle(theme.text3)
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.top, invites.isEmpty ? MXSpace.s : MXSpace.l)
                        .padding(.bottom, MXSpace.xs)
                        .accessibilityAddTraits(.isHeader)
                    if let eventsError {
                        MXErrorState(
                            title: "Detected events did not load.",
                            stillWorks: "Calendar invites above remain available.",
                            fixTitle: "Try again",
                            onFix: { Task { await load() } },
                            details: eventsError
                        )
                    } else {
                        MXHairline()
                        ForEach(extraEvents) { event in
                            eventRow(event)
                            MXHairline()
                        }
                    }
                }
            }
        } else if let loadError {
            MXErrorState(
                title: "Invites did not load.",
                stillWorks: "The invite emails are still in your mail.",
                fixTitle: "Try again",
                onFix: { Task { await load() } },
                details: loadError
            )
        }
    }

    private func row(_ invite: MxrInvite) -> some View {
        let meta = invite.metadata
        return VStack(alignment: .leading, spacing: MXSpace.s) {
            HStack(alignment: .top, spacing: MXSpace.leadGap) {
                MXIcon(.invite, size: .row)
                    .foregroundStyle(meta.isCancelled ? theme.text3 : theme.signal)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    Text(meta.title)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(meta.isCancelled ? theme.text2 : theme.text1)
                        .strikethrough(meta.isCancelled)
                        .lineLimit(2)
                    if !meta.detailLine.isEmpty {
                        Text(meta.detailLine)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                Spacer(minLength: MXSpace.s)
                if let trail = meta.trailLabel {
                    Text(trail)
                        .mxFont(.meta, weight: 600)
                        .foregroundStyle(trailColor(meta))
                }
            }
            .accessibilityElement(children: .combine)
            HStack(spacing: MXSpace.m) {
                if let threadID = invite.thread_id {
                    Button {
                        onNavigate(.thread(threadID: threadID))
                    } label: {
                        HStack(spacing: MXSpace.xs) {
                            MXIcon(.read, size: .meta)
                                .accessibilityHidden(true)
                            Text("Open email")
                        }
                    }
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    .accessibilityLabel("Open the email for \(meta.title)")
                    .accessibilityIdentifier("invites.open.\(invite.id)")
                }
                Button {
                    Task { await exportIcs(messageID: invite.message_id) }
                } label: {
                    HStack(spacing: MXSpace.xs) {
                        if exportingMessageID == invite.message_id {
                            ProgressView().tint(theme.text2)
                        } else {
                            MXIcon(.share, size: .meta)
                                .accessibilityHidden(true)
                        }
                        Text("Export .ics")
                    }
                }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
                .disabled(exportingMessageID != nil)
                .accessibilityLabel("Export calendar file for \(meta.title)")
                .accessibilityIdentifier("invites.export.\(invite.id)")
            }
            .padding(.leading, 28 + MXSpace.leadGap - MXSpace.s)
            if meta.canReply && store.hasCapability("mail_send") {
                HStack(spacing: MXSpace.s) {
                    ForEach(MxrInviteAction.allCases) { action in
                        Button {
                            Task { await stage(invite, action: action) }
                        } label: {
                            HStack(spacing: MXSpace.xs) {
                                if previewingID == "\(invite.id)-\(action.rawValue)" {
                                    ProgressView().tint(theme.text2)
                                }
                                Text(action.title)
                            }
                        }
                        .buttonStyle(MXSecondaryButtonStyle(tone: action == .decline ? .danger : .primary))
                        .disabled(previewingID != nil)
                        .accessibilityIdentifier("invites.\(action.identifierSuffix).\(invite.id)")
                    }
                }
                .padding(.leading, 28 + MXSpace.leadGap)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.m)
        .accessibilityIdentifier("invites.row.\(invite.id)")
    }

    private func trailColor(_ meta: MxrInviteMetadata) -> Color {
        if meta.isCancelled { return theme.danger }
        switch meta.viewer_partstat {
        case "accepted": return theme.ok
        case "declined": return theme.text3
        case "needs_action": return theme.cue
        default: return theme.text2
        }
    }

    private func stage(_ invite: MxrInvite, action: MxrInviteAction) async {
        previewingID = "\(invite.id)-\(action.rawValue)"
        defer { previewingID = nil }
        do {
            let preview = try await store.api.previewInviteReply(messageID: invite.message_id, action: action)
            pending = PendingReply(invite: invite, action: action, preview: preview)
        } catch {
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Could not prepare the reply. \(SystemText.errorMessage(error))",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }

    private func commit(_ reply: PendingReply) async {
        isSending = true
        defer { isSending = false }
        do {
            try await store.api.commitInviteReply(messageID: reply.invite.message_id, action: reply.action)
            pending = nil
            store.showToast(UndoToastState(message: reply.action.doneMessage, glyphName: MXGlyph.check.systemName, canUndo: false))
            await load()
        } catch {
            MXHaptics.shared.failure()
            pending = nil
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "The reply did not send. \(SystemText.errorMessage(error))",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }

    private func eventRow(_ event: MxrCalendarEvent) -> some View {
        let isCancelled = event.stage == "cancelled"
        let title = event.title.isEmpty ? "(no title)" : event.title
        let details = [
            Self.eventKindLabel(event.event_kind),
            Self.eventWhenText(event),
            event.location_or_url,
            event.organizer,
            event.confirmation_ref.map { "Ref \($0)" }
        ]
            .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
            .joined(separator: " · ")

        return VStack(alignment: .leading, spacing: MXSpace.s) {
            HStack(alignment: .top, spacing: MXSpace.leadGap) {
                MXIcon(.calendar, size: .row)
                    .foregroundStyle(isCancelled ? theme.text3 : theme.signal)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    Text(title)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(isCancelled ? theme.text2 : theme.text1)
                        .strikethrough(isCancelled)
                        .lineLimit(2)
                    if !details.isEmpty {
                        Text(details)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                Spacer(minLength: MXSpace.s)
                Text(Self.eventStageLabel(event.stage))
                    .mxFont(.meta, weight: 600)
                    .foregroundStyle(isCancelled ? theme.danger : (event.stage == "updated" ? theme.cue : theme.text2))
            }
            .accessibilityElement(children: .combine)
            HStack(spacing: MXSpace.m) {
                Button {
                    onNavigate(.thread(threadID: event.thread_id))
                } label: {
                    HStack(spacing: MXSpace.xs) {
                        MXIcon(.read, size: .meta)
                            .accessibilityHidden(true)
                        Text("Open email")
                    }
                }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
                .accessibilityLabel("Open the email for \(title)")
                .accessibilityIdentifier("events.open.\(event.id)")

                if event.starts_at_utc != nil {
                    Button {
                        Task { await exportIcs(messageID: event.message_id) }
                    } label: {
                        HStack(spacing: MXSpace.xs) {
                            if exportingMessageID == event.message_id {
                                ProgressView().tint(theme.text2)
                            } else {
                                MXIcon(.share, size: .meta)
                                    .accessibilityHidden(true)
                            }
                            Text("Export .ics")
                        }
                    }
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    .disabled(exportingMessageID != nil)
                    .accessibilityLabel("Export calendar file for \(title)")
                    .accessibilityIdentifier("events.export.\(event.id)")
                }
            }
            .padding(.leading, 28 + MXSpace.leadGap - MXSpace.s)
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.m)
        .accessibilityIdentifier("events.row.\(event.id)")
    }

    private static func eventKindLabel(_ kind: String) -> String {
        switch kind {
        case "meeting": "Meeting"
        case "appointment": "Appointment"
        case "reservation": "Reservation"
        case "ticket_or_social": "Event"
        default: kind
        }
    }

    private static func eventStageLabel(_ stage: String) -> String {
        switch stage {
        case "proposed": "Proposed"
        case "invited": "Invited"
        case "confirmed": "Confirmed"
        case "updated": "Updated"
        case "cancelled": "Cancelled"
        case "reminder": "Reminder"
        case "rsvp_reply": "RSVP reply"
        default: stage
        }
    }

    private static var mondayCalendar: Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.firstWeekday = 2
        return cal
    }

    private static let monthTitleFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.dateFormat = "LLLL yyyy"
        return formatter
    }()

    private static func localDayKey(for date: Date) -> String {
        let comps = Calendar.current.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", comps.year ?? 0, comps.month ?? 1, comps.day ?? 1)
    }

    private static func utcDayKey(for date: Date) -> String {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0) ?? .gmt
        let comps = cal.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", comps.year ?? 0, comps.month ?? 1, comps.day ?? 1)
    }

    private static func dayKeysForSeconds(_ startSeconds: Int64?, end endSeconds: Int64?, allDay: Bool) -> [String] {
        guard let startSeconds else { return [] }
        let startDate = Date(timeIntervalSince1970: TimeInterval(startSeconds))
        let endDate = endSeconds.map { Date(timeIntervalSince1970: TimeInterval($0)) }
        return dayKeysForDates(start: startDate, end: endDate, allDay: allDay)
    }

    private static func dayKeysForDates(start: Date?, end: Date?, allDay: Bool) -> [String] {
        guard let start else { return [] }
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = allDay ? (TimeZone(secondsFromGMT: 0) ?? .gmt) : .current
        let startDay = cal.startOfDay(for: start)
        let lastDay: Date
        if let end, end > start {
            if allDay {
                let inclusive = end.addingTimeInterval(-1)
                lastDay = max(startDay, cal.startOfDay(for: inclusive))
            } else {
                let endStartOfDay = cal.startOfDay(for: end)
                let adjusted = end == endStartOfDay ? end.addingTimeInterval(-1) : end
                lastDay = max(startDay, cal.startOfDay(for: adjusted))
            }
        } else {
            lastDay = startDay
        }
        var keys: [String] = []
        var cursor = startDay
        var guardCount = 0
        while cursor <= lastDay && guardCount < 62 {
            let comps = cal.dateComponents([.year, .month, .day], from: cursor)
            keys.append(String(format: "%04d-%02d-%02d", comps.year ?? 0, comps.month ?? 1, comps.day ?? 1))
            guard let next = cal.date(byAdding: .day, value: 1, to: cursor) else { break }
            cursor = next
            guardCount += 1
        }
        return keys
    }

    private static func caldavWindowForMonth(_ monthDate: Date) -> (startUTC: Int64, endUTC: Int64) {
        let cal = mondayCalendar
        let comps = cal.dateComponents([.year, .month], from: monthDate)
        let first = cal.date(from: comps) ?? monthDate
        let start = cal.date(byAdding: .month, value: -1, to: first) ?? first
        let end = cal.date(byAdding: .month, value: 2, to: first) ?? first
        return (Int64(start.timeIntervalSince1970), Int64(end.timeIntervalSince1970))
    }

    private static func monthGridDates(for monthDate: Date, calendar: Calendar) -> [Date] {
        let comps = calendar.dateComponents([.year, .month], from: monthDate)
        guard let firstOfMonth = calendar.date(from: comps) else { return [] }
        let weekday = calendar.component(.weekday, from: firstOfMonth)
        let offset = (weekday - calendar.firstWeekday + 7) % 7
        guard let gridStart = calendar.date(byAdding: .day, value: -offset, to: firstOfMonth) else { return [] }
        return (0..<42).compactMap { calendar.date(byAdding: .day, value: $0, to: gridStart) }
    }

    private static func caldavWhenText(_ event: MxrCalDavEvent) -> String? {
        if let startSeconds = event.starts_at_utc {
            let startDate = Date(timeIntervalSince1970: TimeInterval(startSeconds))
            let endDate = event.ends_at_utc.map { Date(timeIntervalSince1970: TimeInterval($0)) }
            if event.all_day {
                let utc = TimeZone(secondsFromGMT: 0) ?? .gmt
                let formatter = DateFormatter()
                formatter.dateStyle = .medium
                formatter.timeStyle = .none
                formatter.timeZone = utc
                let startLabel = formatter.string(from: startDate)
                guard let endDate else { return startLabel }
                let inclusiveEnd = endDate > startDate ? endDate.addingTimeInterval(-86_400) : endDate
                let endLabel = formatter.string(from: inclusiveEnd)
                return endLabel == startLabel ? startLabel : "\(startLabel) to \(endLabel)"
            }
            let dateFormatter = DateFormatter()
            dateFormatter.dateStyle = .medium
            dateFormatter.timeStyle = .short
            let startLabel = dateFormatter.string(from: startDate)
            guard let endDate else { return startLabel }
            let sameDay = Calendar.current.isDate(startDate, inSameDayAs: endDate)
            if sameDay {
                let timeFormatter = DateFormatter()
                timeFormatter.dateStyle = .none
                timeFormatter.timeStyle = .short
                return "\(startLabel) to \(timeFormatter.string(from: endDate))"
            }
            return "\(startLabel) to \(dateFormatter.string(from: endDate))"
        }
        if let start = event.starts_at_text, let end = event.ends_at_text {
            return "\(start) to \(end)"
        }
        return event.starts_at_text
    }

    private static func eventWhenText(_ event: MxrCalendarEvent) -> String? {
        if let startSeconds = event.starts_at_utc {
            let startDate = Date(timeIntervalSince1970: TimeInterval(startSeconds))
            let endDate = event.ends_at_utc.map { Date(timeIntervalSince1970: TimeInterval($0)) }
            if event.all_day {
                let utc = TimeZone(secondsFromGMT: 0) ?? .gmt
                let formatter = DateFormatter()
                formatter.dateStyle = .medium
                formatter.timeStyle = .none
                formatter.timeZone = utc
                let startLabel = formatter.string(from: startDate)
                guard let endDate else { return startLabel }
                let inclusiveEnd = endDate > startDate ? endDate.addingTimeInterval(-86_400) : endDate
                let endLabel = formatter.string(from: inclusiveEnd)
                return endLabel == startLabel ? startLabel : "\(startLabel) to \(endLabel)"
            }
            let dateFormatter = DateFormatter()
            dateFormatter.dateStyle = .medium
            dateFormatter.timeStyle = .short
            let startLabel = dateFormatter.string(from: startDate)
            guard let endDate else { return startLabel }
            let sameDay = Calendar.current.isDate(startDate, inSameDayAs: endDate)
            if sameDay {
                let timeFormatter = DateFormatter()
                timeFormatter.dateStyle = .none
                timeFormatter.timeStyle = .short
                return "\(startLabel) to \(timeFormatter.string(from: endDate))"
            }
            return "\(startLabel) to \(dateFormatter.string(from: endDate))"
        }
        if let start = event.starts_at_text, let end = event.ends_at_text {
            return "\(start) to \(end)"
        }
        return event.starts_at_text
    }

    private func exportIcs(messageID: String) async {
        exportingMessageID = messageID
        defer { exportingMessageID = nil }
        do {
            let response = try await store.api.exportCalendarIcs(messageID: messageID)
            let rawName = URL(fileURLWithPath: response.filename).lastPathComponent
            let safeName = rawName.isEmpty || rawName == "." || rawName == ".." ? "event.ics" : rawName
            let dir = FileManager.default.temporaryDirectory
                .appendingPathComponent("mxr-ics-\(UUID().uuidString)", isDirectory: true)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let fileURL = dir.appendingPathComponent(safeName)
            try Data(response.ics.utf8).write(to: fileURL, options: .atomic)
            cleanupExportedIcs()
            exportedIcsTempDir = dir
            exportedIcs = MailURLItem(url: fileURL)
        } catch {
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                return
            }
            store.showToast(UndoToastState(
                message: "Could not export .ics. \(SystemText.errorMessage(error))",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }

    private func cleanupExportedIcs() {
        exportedIcs = nil
        guard let dir = exportedIcsTempDir else { return }
        exportedIcsTempDir = nil
        try? FileManager.default.removeItem(at: dir)
    }

    private func load() async {
        guard !store.isSampleMode, !isLoading else { return }
        isLoading = true
        defer { isLoading = false }
        let api = store.api
        let accountID = store.selectedAccountID
        async let invitesTask: Result<[MxrInvite], Error> = {
            do {
                return .success(try await api.fetchInvites(accountID: accountID))
            } catch {
                return .failure(error)
            }
        }()
        async let eventsTask: Result<[MxrCalendarEvent], Error> = {
            do {
                return .success(try await api.fetchCalendarEvents(accountID: accountID))
            } catch {
                return .failure(error)
            }
        }()
        let window = Self.caldavWindowForMonth(displayMonth)
        async let caldavTask: Result<MxrCalDavEventsResponse, Error> = {
            do {
                return .success(try await api.fetchCalDavEvents(
                    startUTC: window.startUTC,
                    endUTC: window.endUTC,
                    limit: 500
                ))
            } catch {
                return .failure(error)
            }
        }()
        let (invitesResult, eventsResult, caldavResult) = await (invitesTask, eventsTask, caldavTask)
        switch invitesResult {
        case .success(let loaded):
            invites = loaded
            loadError = nil
        case .failure(let error) where error is CancellationError:
            return
        case .failure(let error):
            loadError = SystemText.errorMessage(error)
        }
        switch eventsResult {
        case .success(let loaded):
            events = loaded
            eventsError = nil
        case .failure(let error) where error is CancellationError:
            return
        case .failure(let error):
            eventsError = SystemText.errorMessage(error)
        }
        switch caldavResult {
        case .success(let loaded):
            caldav = loaded
            caldavError = nil
        case .failure(let error) where error is CancellationError:
            return
        case .failure(let error):
            caldavError = SystemText.errorMessage(error)
        }
    }

    private func loadCalDavForMonth() async {
        guard !store.isSampleMode else { return }
        let window = Self.caldavWindowForMonth(displayMonth)
        do {
            let loaded = try await store.api.fetchCalDavEvents(
                startUTC: window.startUTC,
                endUTC: window.endUTC,
                limit: 500
            )
            caldav = loaded
            caldavError = nil
        } catch is CancellationError {
            return
        } catch {
            caldavError = SystemText.errorMessage(error)
        }
    }
}

private struct InviteReplyProofSheet: View {
    @Environment(\.mxTheme) private var theme

    let title: String
    let action: MxrInviteAction
    let preview: MxrInviteReplyPreview
    let isSending: Bool
    let onSend: () -> Void
    let onCancel: () -> Void

    private var heading: String {
        switch action {
        case .accept: "Accept \(title)?"
        case .tentative: "Reply maybe to \(title)?"
        case .decline: "Decline \(title)?"
        }
    }

    private var sendTitle: String {
        switch action {
        case .accept: "Accept and send"
        case .tentative: "Reply maybe"
        case .decline: "Decline and send"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.m) {
                    Text(heading)
                        .mxFont(.title)
                        .foregroundStyle(theme.text1)
                        .accessibilityAddTraits(.isHeader)
                    Text("This reply goes to the organizer. It cannot be unsent.")
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                    MXHairline()
                    fact("To", preview.organizer_email)
                    if !preview.attendee_email.isEmpty {
                        fact("From", preview.attendee_email)
                    }
                    fact("Subject", preview.subject)
                    if !preview.body_text.isEmpty {
                        Text(preview.body_text)
                            .mxFont(.reading)
                            .foregroundStyle(theme.text1)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    ForEach(Array(preview.warnings.enumerated()), id: \.offset) { _, warning in
                        HStack(alignment: .top, spacing: MXSpace.s) {
                            MXIcon(.warning, size: .meta)
                                .foregroundStyle(theme.cue)
                            Text(warning)
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.xl)
                .padding(.bottom, MXSpace.l)
            }
            MXHairline()
            VStack(spacing: MXSpace.s) {
                Button(action: onSend) {
                    HStack(spacing: MXSpace.s) {
                        if isSending { ProgressView().tint(theme.onSignal) }
                        Text(sendTitle)
                    }
                }
                .buttonStyle(.mxPrimaryFullWidth)
                .disabled(isSending)
                .accessibilityIdentifier("invites.send")
                Button("Cancel", action: onCancel)
                    .buttonStyle(MXQuietButtonStyle(tone: .secondary))
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.l)
        }
        .background(theme.inkOverlay)
        .presentationDetents([.medium, .large])
        .presentationBackground(theme.inkOverlay)
        .presentationDragIndicator(.visible)
    }

    private func fact(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: MXSpace.m) {
            Text(label)
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .frame(width: 64, alignment: .leading)
            Text(value.isEmpty ? "Unknown" : value)
                .mxFont(.body)
                .foregroundStyle(theme.text1)
                .textSelection(.enabled)
        }
    }
}
