import SwiftUI

public struct RecoveryView: View {
    private struct ActivationPreview {
        let owner: MxrWorkspaceIdentity
        let result: MxrRecoveryAction
    }

    private struct DraftPreview {
        let owner: MxrWorkspaceIdentity
        let draft: MxrRecoveryHeldDraft
        let result: MxrRecoveryAction
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    @State private var supported: Bool?
    @State private var status: MxrRecoveryStatus?
    @State private var loadError: String?
    @State private var ownerStopped = false
    @State private var activationPreview: ActivationPreview?
    @State private var draftPreview: DraftPreview?
    @State private var busy: String?
    @State private var notice: String?
    @State private var actionError: String?

    public init() {}

    private var currentOwner: MxrWorkspaceIdentity? {
        guard let status else { return nil }
        return MxrWorkspaceIdentity(workspace_id: status.workspace_id, recovery_generation: status.recovery_generation)
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                SystemIntro("A restored profile holds old queued work and drafts until you review them here.")
                if store.isSampleMode {
                    SystemSampleNotice()
                } else {
                    MXSkeletonList(isLoading: supported == nil && loadError == nil, rowCount: 4, hasLead: false) {
                        content
                    }
                }
            }
            .padding(.bottom, MXSpace.xxl)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle("Recovery")
        .mxOfflineBanner(store.offlineBannerMessage)
        .refreshable { await load() }
        .task {
            guard !store.isSampleMode else { return }
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(15))
            }
        }
    }

    @ViewBuilder
    private var content: some View {
        if supported == false {
            MXEmptyState(title: "This server does not support recovery.", next: "Update mxr on your computer to use it.")
        } else if let status {
            if let loadError {
                messageLine("Could not refresh. \(loadError)", tone: .danger)
            }
            if !status.needsAttention {
                MXEmptyState(title: "Nothing to recover.", next: "This profile is running normally.")
            } else {
                summary(status)
                if let notice { messageLine(notice, tone: .ok) }
                if let actionError { messageLine(actionError, tone: .danger) }
                if status.restore_pending { activationSection(status) }
                if !status.retained_intentions.isEmpty { intentionsSection(status) }
                if !status.held_drafts.isEmpty { draftsSection(status) }
            }
        } else if let loadError {
            MXErrorState(
                title: "Recovery status did not load.",
                stillWorks: "Mail on this phone still works.",
                fixTitle: "Try again",
                onFix: { Task { await load() } },
                details: loadError
            )
        }
    }

    private func summary(_ status: MxrRecoveryStatus) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            Text(status.restore_pending ? "Restored profile is paused" : "Restored profile recovery")
                .mxFont(.title)
                .foregroundStyle(theme.text1)
            Text("Old queued work will not replay. A backup may predate a send, so missing evidence does not prove the provider did not accept it. Original drafts stay held, including after activation.")
                .mxFont(.body)
                .foregroundStyle(theme.text2)
                .fixedSize(horizontal: false, vertical: true)
            Text(status.countsLine)
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.m)
    }

    private func activationSection(_ status: MxrRecoveryStatus) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            MXSectionHeader("Activate")
            VStack(alignment: .leading, spacing: MXSpace.m) {
                Toggle(isOn: $ownerStopped) {
                    Text("I stopped the previous mxr owner and will keep it stopped.")
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                }
                .tint(theme.signal)
                .accessibilityIdentifier("recovery.ownerStopped")
                if let preview = activationPreview {
                    Text("Review this preview, then confirm.")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                    previewFacts(preview.result.status)
                    actionButton("Confirm activation", id: "activate-confirm", primary: true) {
                        await activate(confirm: true)
                    }
                    .disabled(!ownerStopped)
                    .accessibilityIdentifier("recovery.activate.confirm")
                } else {
                    actionButton("Preview activation", id: "activate-preview", primary: false) {
                        await activate(confirm: false)
                    }
                    .disabled(!ownerStopped)
                    .accessibilityIdentifier("recovery.activate.preview")
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.bottom, MXSpace.m)
        }
    }

    private func previewFacts(_ result: MxrRecoveryStatus) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xxs) {
            Text(result.restore_pending ? "Restore stays paused." : "Restore will finish.")
            Text(result.countsLine)
        }
        .mxFont(.meta)
        .foregroundStyle(theme.text1)
        .padding(MXSpace.m)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(theme.inkLamp, in: RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
    }

    private func intentionsSection(_ status: MxrRecoveryStatus) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            MXSectionHeader("Retained work", count: status.retained_intentions.count)
            ForEach(status.retained_intentions) { intent in
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    Text(intent.kind.replacingOccurrences(of: "_", with: " "))
                        .mxFont(.bodyStrong)
                        .foregroundStyle(theme.text1)
                    Text(intentLine(intent))
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text2)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.s)
                .accessibilityElement(children: .combine)
                MXHairline()
            }
        }
    }

    private func intentLine(_ intent: MxrRecoveryRetainedIntent) -> String {
        var line = "\(intent.original_id) · \(intent.original_state)"
        if let ref = intent.outcome_reference, !ref.isEmpty { line += " (\(ref))" }
        return line
    }

    private func draftsSection(_ status: MxrRecoveryStatus) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            MXSectionHeader("Held drafts", count: status.held_drafts.count)
            ForEach(status.held_drafts) { draft in
                VStack(alignment: .leading, spacing: MXSpace.s) {
                    Text(draft.subject.isEmpty ? "(no subject)" : draft.subject)
                        .mxFont(.bodyStrong)
                        .foregroundStyle(theme.text1)
                    Text("Original \(draft.draft_id), revision \(draft.revision)")
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text2)
                        .textSelection(.enabled)
                    if let prepared = draft.prepared_draft_id {
                        Text("New draft: \(prepared)")
                            .mxFont(.meta, mono: true)
                            .foregroundStyle(theme.ok)
                            .textSelection(.enabled)
                    } else if status.canPrepare(draft) {
                        if let preview = draftPreview, preview.draft.draft_id == draft.draft_id {
                            draftPreviewView(preview)
                        } else {
                            actionButton("Preview new draft", id: "draft-preview-\(draft.draft_id)", primary: false) {
                                await prepare(draft, confirm: false)
                            }
                            .accessibilityIdentifier("recovery.draft.preview.\(draft.draft_id)")
                        }
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.m)
                MXHairline()
            }
        }
    }

    private func draftPreviewView(_ preview: DraftPreview) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            Text("Review the new draft before you confirm. The original draft and its evidence stay held.")
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
                .fixedSize(horizontal: false, vertical: true)
            if let prepared = preview.result.prepared_draft {
                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    draftFact("To", addresses(prepared.to))
                    if !prepared.cc.isEmpty { draftFact("Cc", addresses(prepared.cc)) }
                    if !prepared.bcc.isEmpty { draftFact("Bcc", addresses(prepared.bcc)) }
                    draftFact("Subject", prepared.subject.isEmpty ? "(no subject)" : prepared.subject)
                    if !prepared.body.isEmpty {
                        Text(prepared.body)
                            .mxFont(.reading)
                            .foregroundStyle(theme.text1)
                            .lineLimit(12)
                            .textSelection(.enabled)
                    }
                    if !prepared.attachments.isEmpty {
                        draftFact("Files", prepared.attachments.joined(separator: ", "))
                    }
                }
                .padding(MXSpace.m)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(theme.inkLamp, in: RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
            }
            Text("Confirming creates a separate local draft for normal review. It does not send.")
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: MXSpace.s) {
                actionButton("Confirm new draft", id: "draft-confirm-\(preview.draft.draft_id)", primary: true) {
                    await prepare(preview.draft, confirm: true)
                }
                .accessibilityIdentifier("recovery.draft.confirm.\(preview.draft.draft_id)")
                Button("Cancel") { draftPreview = nil }
                    .buttonStyle(MXQuietButtonStyle(tone: .secondary))
            }
        }
    }

    private func draftFact(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
            Text(label)
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .frame(width: 56, alignment: .leading)
            Text(value)
                .mxFont(.meta)
                .foregroundStyle(theme.text1)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func addresses(_ list: [MxrAddress]) -> String {
        guard !list.isEmpty else { return "No recipients" }
        return list.map { address in
            guard let name = address.name, !name.isEmpty else { return address.email }
            return "\(name) <\(address.email)>"
        }.joined(separator: ", ")
    }

    @ViewBuilder
    private func actionButton(_ title: String, id: String, primary: Bool, perform: @escaping () async -> Void) -> some View {
        let button = Button {
            Task {
                busy = id
                await perform()
                busy = nil
            }
        } label: {
            HStack(spacing: MXSpace.s) {
                if busy == id { ProgressView().tint(primary ? theme.onSignal : theme.text2) }
                Text(title)
            }
        }
        .disabled(busy != nil)
        if primary {
            button.buttonStyle(MXPrimaryButtonStyle())
        } else {
            button.buttonStyle(MXSecondaryButtonStyle())
        }
    }

    private func messageLine(_ text: String, tone: MXTone) -> some View {
        Text(text)
            .mxFont(.meta)
            .foregroundStyle(tone.color(in: theme))
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.xs)
    }

    private func activate(confirm: Bool) async {
        notice = nil
        actionError = nil
        guard let owner = confirm ? activationPreview?.owner : currentOwner else { return }
        if confirm, let current = currentOwner, current != owner {
            activationPreview = nil
            actionError = "The workspace changed. Preview activation again before you confirm."
            return
        }
        do {
            let result = try await store.api.activateRecovery(expected: owner, sourceOwnerStopped: ownerStopped, confirm: confirm)
            if confirm {
                activationPreview = nil
                status = result.status
                notice = "Recovery action finished."
            } else {
                activationPreview = ActivationPreview(owner: owner, result: result)
            }
        } catch {
            handle(error, clearsActivation: true)
        }
    }

    private func prepare(_ draft: MxrRecoveryHeldDraft, confirm: Bool) async {
        notice = nil
        actionError = nil
        guard let owner = confirm ? draftPreview?.owner : currentOwner else { return }
        if confirm, let current = currentOwner, current != owner {
            draftPreview = nil
            actionError = "The workspace changed. Preview the draft again before you confirm."
            return
        }
        do {
            let result = try await store.api.prepareRecoveredDraft(
                expected: owner,
                draftID: draft.draft_id,
                expectedRevision: draft.revision,
                confirm: confirm
            )
            if confirm {
                draftPreview = nil
                status = result.status
                notice = "New draft ready. Find it in Drafts."
            } else {
                draftPreview = DraftPreview(owner: owner, draft: draft, result: result)
            }
        } catch {
            handle(error, clearsActivation: false)
        }
    }

    private func handle(_ error: Error, clearsActivation: Bool) {
        if store.askForPermission(ifNeededBy: error) { return }
        MXHaptics.shared.failure()
        if let api = error as? MxrAPIError, api.isWorkspaceConflict {
            if clearsActivation { activationPreview = nil } else { draftPreview = nil }
            actionError = "The workspace changed. Preview again before you confirm."
            Task { await load() }
        } else {
            actionError = SystemText.errorMessage(error)
        }
    }

    private func load() async {
        guard !store.isSampleMode else { return }
        do {
            if supported != true {
                let admin = try await store.api.fetchAdminStatusFull()
                supported = admin.recovery_supported
                guard admin.recovery_supported else {
                    loadError = nil
                    return
                }
            }
            status = try await store.api.fetchRecoveryStatus()
            loadError = nil
        } catch is CancellationError {
            return
        } catch {
            loadError = SystemText.errorMessage(error)
        }
    }
}
