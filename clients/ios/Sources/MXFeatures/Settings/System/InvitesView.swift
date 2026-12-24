import MxrCore
import SwiftUI

public struct InvitesView: View {
    private struct PendingReply: Identifiable {
        let invite: MxrInvite
        let action: MxrInviteAction
        let preview: MxrInviteReplyPreview
        var id: String { "\(invite.id)-\(action.rawValue)" }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let onNavigate: (AppRoute) -> Void

    @State private var invites: [MxrInvite]?
    @State private var events: [MxrCalendarEvent]?
    @State private var loadError: String?
    @State private var eventsError: String?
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

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                SystemIntro("Calendar invites and dated events found in your mail. Replies show you what goes out before they send.")
                if store.isSampleMode {
                    SystemSampleNotice()
                } else {
                    MXSkeletonList(
                        isLoading: invites == nil && events == nil && loadError == nil && eventsError == nil,
                        rowCount: 6,
                        hasLead: true
                    ) {
                        content
                    }
                }
            }
            .padding(.bottom, MXSpace.xxl)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle("Invites")
        .mxOfflineBanner(store.offlineBannerMessage)
        .refreshable { await load() }
        .task(id: store.selectedAccountID) { await load() }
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
        let (invitesResult, eventsResult) = await (invitesTask, eventsTask)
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
