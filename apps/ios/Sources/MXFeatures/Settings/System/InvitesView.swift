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
    @State private var loadError: String?
    @State private var isLoading = false
    @State private var previewingID: String?
    @State private var pending: PendingReply?
    @State private var isSending = false
    @State private var permission: MxrPermissionRequired?

    public init(onNavigate: @escaping (AppRoute) -> Void) {
        self.onNavigate = onNavigate
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                SystemIntro("Calendar invites found in your mail. Replies show you what goes out before they send.")
                if store.isSampleMode {
                    SystemSampleNotice()
                } else {
                    MXSkeletonList(isLoading: invites == nil && loadError == nil, rowCount: 6, hasLead: true) {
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
        .permissionSheet($permission)
    }

    @ViewBuilder
    private var content: some View {
        if let invites {
            if let loadError {
                Text("Could not refresh. \(loadError)")
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.bottom, MXSpace.s)
            }
            if invites.isEmpty {
                MXEmptyState(
                    title: "No calendar invites",
                    next: "Invites in synced mail show up here, ready to accept or decline."
                )
            } else {
                MXHairline()
                ForEach(invites) { invite in
                    row(invite)
                    MXHairline()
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
                .padding(.leading, 28 + MXSpace.leadGap - MXSpace.s)
                .accessibilityLabel("Open the email for \(meta.title)")
                .accessibilityIdentifier("invites.open.\(invite.id)")
            }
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

    private func load() async {
        guard !store.isSampleMode, !isLoading else { return }
        isLoading = true
        defer { isLoading = false }
        do {
            invites = try await store.api.fetchInvites(accountID: store.selectedAccountID)
            loadError = nil
        } catch is CancellationError {
            return
        } catch {
            loadError = SystemText.errorMessage(error)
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
