import SwiftUI

struct UnsubscribeTarget: Identifiable, Hashable {
    let address: String
    let name: String
    let accountID: String?

    var id: String { "\(accountID ?? "all"):\(address.lowercased())" }
}

struct UnsubscribeSenderSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL

    let target: UnsubscribeTarget
    var readingIssues: [MxrReadingItem] = []
    let onDone: (MxrUnsubscribePurgeResult) -> Void

    @State private var preview: MxrUnsubscribePurgeResult?
    @State private var loadError: String?
    @State private var isLoading = false
    @State private var committing: Bool?
    @State private var permission: MxrPermissionRequired?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: MXSpace.m) {
                    Text("Unsubscribe from \(target.name)?")
                        .mxFont(.title)
                        .foregroundStyle(theme.text1)
                        .accessibilityAddTraits(.isHeader)
                    Text(target.address)
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                    content
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.l)
            }
            .background(theme.inkOverlay.ignoresSafeArea())
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(theme.text2)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .task { await loadPreview() }
    }

    @ViewBuilder
    private var content: some View {
        if store.isSampleMode {
            Text("Connect your server to unsubscribe. Sample mail has no real senders.")
                .mxFont(.body)
                .foregroundStyle(theme.text2)
        } else if let permission {
            PermissionNeededView(permission: permission) {
                self.permission = nil
                Task { await loadPreview() }
            }
        } else if let preview {
            VStack(alignment: .leading, spacing: MXSpace.s) {
                Text(preview.method.summary)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                Text(preview.footprintLine)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
            }
            if !readingIssues.isEmpty {
                readingList
            }
            MXHairline()
            if preview.hasMethod {
                MXPrimaryButton(unsubscribeTitle(preview), fullWidth: true) {
                    Task { await commit(preview, archive: false) }
                }
                .disabled(committing != nil)
                .accessibilityIdentifier("unsubscribe.commit")
            }
            if preview.message_count > 0 {
                MXSecondaryButton(
                    archiveTitle(preview),
                    fullWidth: true
                ) {
                    Task { await commit(preview, archive: true) }
                }
                .disabled(committing != nil)
                .accessibilityIdentifier("unsubscribe.commitArchive")
            }
            if !preview.hasMethod && preview.message_count == 0 {
                Text("There is nothing to do for this sender.")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
            }
            Text("Archived mail stays in All mail and search. Undo works for a minute.")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
                .fixedSize(horizontal: false, vertical: true)
        } else if let loadError {
            MXErrorState(
                title: "Could not check this sender.",
                stillWorks: "Nothing has changed.",
                fixTitle: "Try again",
                onFix: { Task { await loadPreview() } },
                details: loadError
            )
        } else {
            HStack(spacing: MXSpace.s) {
                ProgressView().tint(theme.text3)
                Text("Checking how to unsubscribe")
                    .mxFont(.body)
                    .foregroundStyle(theme.text2)
            }
            .frame(minHeight: MXHit.min)
        }
    }

    private var readingList: some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            Text(readingIssues.count == 1 ? "This issue leaves Reading." : "These \(readingIssues.count) issues leave Reading.")
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
            ForEach(readingIssues) { issue in
                HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                    Text(issue.title)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .lineLimit(2)
                    Spacer(minLength: MXSpace.s)
                    Text(MXDate.compact(issue.arrived_at))
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                }
                .accessibilityElement(children: .combine)
            }
        }
        .accessibilityIdentifier("unsubscribe.readingIssues")
    }

    private func unsubscribeTitle(_ preview: MxrUnsubscribePurgeResult) -> String {
        if committing == false { return "Unsubscribing" }
        return preview.method.opensPage == nil ? "Unsubscribe" : "Open unsubscribe page"
    }

    private func archiveTitle(_ preview: MxrUnsubscribePurgeResult) -> String {
        let count = Int(preview.message_count)
        if committing == true { return "Working" }
        guard preview.hasMethod else { return "Archive \(count)" }
        return preview.method.opensPage == nil ? "Unsubscribe and archive \(count)" : "Open page and archive \(count)"
    }

    private func loadPreview() async {
        guard !store.isSampleMode, preview == nil, !isLoading else { return }
        isLoading = true
        defer { isLoading = false }
        do {
            preview = try await store.api.previewUnsubscribe(address: target.address, accountID: target.accountID)
            loadError = nil
        } catch {
            permission = MxrPermissionRequired.from(error)
            loadError = error.localizedDescription
        }
    }

    private func commit(_ preview: MxrUnsubscribePurgeResult, archive: Bool) async {
        if preview.hasMethod, let page = preview.method.opensPage, !preview.handsPageToDevice {
            await openOnPhone(page, preview: preview, archive: archive)
            return
        }
        guard let token = preview.preview_token else {
            loadError = "The preview expired. Check again."
            self.preview = nil
            return
        }
        committing = archive
        defer { committing = nil }
        do {
            let result = try await store.api.commitUnsubscribe(
                address: target.address,
                accountID: target.accountID,
                previewToken: token,
                archive: archive,
                archiveOnNoMethod: !preview.hasMethod
            )
            if result.status == MxrUnsubscribePurgeResult.openedPageStatus, result.pageToOpen == nil {
                MXHaptics.shared.failure()
                self.preview = nil
                loadError = "The sender's unsubscribe link is not a web page address."
                return
            }
            MXHaptics.shared.screeningChoice()
            dismiss()
            if let page = result.pageToOpen { openURL(page) }
            onDone(result)
        } catch {
            MXHaptics.shared.failure()
            self.preview = nil
            permission = MxrPermissionRequired.from(error)
            loadError = error.localizedDescription
        }
    }

    private func openOnPhone(_ page: String, preview: MxrUnsubscribePurgeResult, archive: Bool) async {
        guard let url = URL(string: page), let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http" else {
            MXHaptics.shared.failure()
            self.preview = nil
            loadError = "The sender's unsubscribe link is not a web page address."
            return
        }
        committing = archive
        defer { committing = nil }
        var archived: MxrMutationResult?
        if archive, !preview.message_ids.isEmpty {
            do {
                archived = try await store.api.mutateReadAndArchive(messageIDs: preview.message_ids).result
            } catch {
                MXHaptics.shared.failure()
                self.preview = nil
                permission = MxrPermissionRequired.from(error)
                loadError = error.localizedDescription
                return
            }
        }
        MXHaptics.shared.screeningChoice()
        dismiss()
        openURL(url)
        onDone(preview.openedOnPhone(archived: archived))
    }
}

extension AppStore {
    func announceUnsubscribe(
        _ result: MxrUnsubscribePurgeResult,
        name: String,
        readingMutationID: String? = nil,
        note: String? = nil
    ) {
        let archived = Int(result.archived_count)
        var message: String
        switch result.status {
        case "archive_only": message = "Archived \(MailText.plural(archived, "email")) from \(name)"
        case "no_method": message = "No unsubscribe link for \(name)"
        case MxrUnsubscribePurgeResult.openedPageStatus:
            message = archived > 0
                ? "Opened the unsubscribe page for \(name) and archived \(archived)"
                : "Opened the unsubscribe page for \(name). Finish there."
        default:
            message = archived > 0
                ? "Unsubscribed from \(name) and archived \(archived)"
                : "Unsubscribed from \(name)"
        }
        if let note { message = "\(MxrSentence.ended(message)) \(note)" }
        let mutationIDs = [archived > 0 ? result.mutation_id : nil, readingMutationID].compactMap { $0 }
        showToast(UndoToastState(
            message: message,
            glyphName: MXGlyph.unsubscribe.systemName,
            canUndo: !mutationIDs.isEmpty
        ) { [weak self] in
            guard let self, !mutationIDs.isEmpty else { return }
            do {
                try await self.api.undoMutations(mutationIDs)
            } catch {
                ModeFeedback.failed(self, error, "Could not undo.")
            }
            await self.refreshAll()
            if readingMutationID != nil { await self.reloadReading() }
        })
    }
}
