import SwiftUI

public struct SenderPageView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let email: String
    private let accountID: String?
    private let name: String?
    private let onNavigate: (AppRoute) -> Void

    @State private var profile: MxrSenderProfile?
    @State private var hasLoaded = false
    @State private var isLoading = false
    @State private var loadError: String?
    @State private var resolvingIDs: Set<String> = []
    @State private var unsubscribeTarget: UnsubscribeTarget?

    public init(email: String, accountID: String? = nil, name: String? = nil, onNavigate: @escaping (AppRoute) -> Void) {
        self.email = email
        self.accountID = accountID
        self.name = name
        self.onNavigate = onNavigate
    }

    private var resolvedAccountID: String? {
        accountID ?? store.selectedAccountID ?? store.accounts.first?.id
    }

    private var displayName: String {
        if let profile { return profile.title }
        if let name, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return name }
        return email
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                header
                if let profile {
                    sections(profile)
                } else if isLoading || !hasLoaded {
                    MXSkeletonList(isLoading: true, rowCount: 6, hasLead: true) { EmptyView() }
                } else if let loadError {
                    MXErrorState(
                        title: "This sender did not load.",
                        stillWorks: "Their mail still opens from Inbox and search.",
                        fixTitle: "Try again",
                        onFix: { Task { await load() } },
                        details: loadError
                    )
                } else {
                    MXEmptyState(
                        title: "No history with this sender yet.",
                        next: "It builds up as their mail syncs."
                    )
                }
            }
            .padding(.bottom, 80)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle("Sender")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button {
                        searchTheirMail()
                    } label: {
                        Label("Search their mail", systemImage: MXGlyph.search.systemName)
                    }
                    Button {
                        UIPasteboard.general.string = email
                        store.showToast(UndoToastState(message: "Copied \(email)", glyphName: MXGlyph.copy.systemName, canUndo: false))
                    } label: {
                        Label("Copy address", systemImage: MXGlyph.copy.systemName)
                    }
                    Button {
                        Task { await load() }
                    } label: {
                        Label("Refresh", systemImage: MXGlyph.retry.systemName)
                    }
                } label: {
                    MXIcon(.more, size: .toolbar)
                        .foregroundStyle(theme.text2)
                        .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                }
                .accessibilityLabel("More")
                .accessibilityIdentifier("sender.more")
            }
        }
        .mxOfflineBanner(store.offlineBannerMessage)
        .refreshable { await load() }
        .task(id: email) { await load() }
        .sheet(item: $unsubscribeTarget) { target in
            UnsubscribeSenderSheet(target: target) { result in
                store.announceUnsubscribe(result, name: target.name)
                Task { await load() }
            }
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: MXSpace.m) {
            HStack(alignment: .center, spacing: MXSpace.m) {
                MXAvatar(name: displayName, size: 56)
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    Text(displayName)
                        .mxFont(.display)
                        .foregroundStyle(theme.text1)
                        .lineLimit(2)
                        .accessibilityAddTraits(.isHeader)
                    if displayName != email {
                        Text(email)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .textSelection(.enabled)
                    }
                }
            }
            if let profile {
                let badges = badges(profile)
                if !badges.isEmpty {
                    Text(badges.joined(separator: " · "))
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                }
                HStack(spacing: MXSpace.s) {
                    MXSecondaryButton("Search their mail", glyph: .search) {
                        searchTheirMail()
                    }
                    .accessibilityIdentifier("sender.search")
                    if profile.is_list_sender {
                        MXSecondaryButton("Unsubscribe", glyph: .unsubscribe) {
                            unsubscribeTarget = UnsubscribeTarget(address: email, name: displayName, accountID: profile.account_id)
                        }
                        .accessibilityIdentifier("sender.unsubscribe")
                    }
                }
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.top, MXSpace.l)
        .padding(.bottom, MXSpace.m)
    }

    private func badges(_ profile: MxrSenderProfile) -> [String] {
        var parts: [String] = []
        if profile.is_list_sender { parts.append("Mailing list") }
        if profile.open_thread_count > 0 { parts.append("\(profile.open_thread_count) open") }
        return parts
    }

    @ViewBuilder
    private func sections(_ profile: MxrSenderProfile) -> some View {
        if !profile.recent_messages.isEmpty {
            MXSectionHeader("Recent mail", count: profile.recent_messages.count)
            let ids = profile.recent_messages.map(\.thread_id)
            ForEach(Array(profile.recent_messages.enumerated()), id: \.element.id) { index, message in
                recentRow(message, index: index, threadIDs: ids)
                MXHairline()
                    .padding(.leading, MXSpace.pageX)
            }
        }

        if let relationship = profile.relationship {
            relationshipSection(relationship)
        }

        MXSectionHeader("Numbers")
        factGroup(numberFacts(profile))

        MXSectionHeader("Timeline")
        factGroup(timelineFacts(profile))

        let storage = storageFacts(profile)
        if !storage.isEmpty {
            MXSectionHeader("Storage")
            factGroup(storage)
        }
    }

    private func recentRow(_ message: MxrSenderEmailReference, index: Int, threadIDs: [String]) -> some View {
        Button {
            store.litRowID = message.id
            onNavigate(.thread(threadID: message.thread_id, listThreadIDs: threadIDs, index: index))
        } label: {
            HStack(alignment: .top, spacing: MXSpace.m) {
                MXIcon(message.direction == "outbound" ? .sent : .inbox, size: .row)
                    .foregroundStyle(theme.text3)
                    .frame(width: 24)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(message.subject.isEmpty ? "No subject" : message.subject)
                        .mxFont(.body)
                        .foregroundStyle(theme.text1)
                        .lineLimit(1)
                    if !message.snippet.isEmpty {
                        Text(message.snippet)
                            .mxFont(.meta)
                            .foregroundStyle(theme.text2)
                            .lineLimit(2)
                    }
                }
                Spacer(minLength: MXSpace.s)
                VStack(alignment: .trailing, spacing: 2) {
                    MXRowTime(MXDate.compact(message.date))
                    if message.has_attachments {
                        MXIcon(.attachment, size: .meta)
                            .foregroundStyle(theme.text3)
                    }
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.s)
            .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
            .background(store.litRowID == message.id ? theme.inkLamp : theme.inkLamp.opacity(0))
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .accessibilityIdentifier("sender.recent.\(message.message_id)")
    }

    @ViewBuilder
    private func relationshipSection(_ relationship: MxrRelationshipProfile) -> some View {
        let summary = relationship.summary?.text.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let topics = relationship.summary?.known_topics ?? []
        if !summary.isEmpty || !topics.isEmpty || relationship.drift != nil || !relationship.open_commitments.isEmpty {
            MXSectionHeader("About")
            VStack(alignment: .leading, spacing: MXSpace.s) {
                if let drift = relationship.drift {
                    HStack(alignment: .top, spacing: MXSpace.s) {
                        MXIcon(.warning, size: .meta)
                            .foregroundStyle(theme.cue)
                        Text(drift.reason)
                            .mxFont(.meta)
                            .foregroundStyle(theme.cue)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                if !summary.isEmpty {
                    Text(summary)
                        .mxFont(.reading)
                        .foregroundStyle(theme.text1)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
                if !topics.isEmpty {
                    Text("Topics: \(topics.joined(separator: ", "))")
                        .mxFont(.meta)
                        .foregroundStyle(theme.text2)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.bottom, MXSpace.s)
            if !relationship.open_commitments.isEmpty {
                MXSectionHeader("Promises", count: relationship.open_commitments.count)
                ForEach(relationship.open_commitments.prefix(5)) { commitment in
                    commitmentRow(commitment)
                    MXHairline()
                        .padding(.leading, MXSpace.pageX)
                }
            }
        }
    }

    private func commitmentRow(_ commitment: MxrCommitment) -> some View {
        HStack(alignment: .top, spacing: MXSpace.m) {
            VStack(alignment: .leading, spacing: 2) {
                Text(commitment.what)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                Text(commitmentDetail(commitment))
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
            }
            Spacer(minLength: MXSpace.s)
            if !store.isSampleMode {
                Button(resolvingIDs.contains(commitment.id) ? "Resolving" : "Resolve") {
                    Task { await resolve(commitment) }
                }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
                .disabled(resolvingIDs.contains(commitment.id))
                .accessibilityIdentifier("sender.commitment.resolve.\(commitment.id)")
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .contentShape(Rectangle())
        .onTapGesture {
            onNavigate(.thread(threadID: commitment.thread_id))
        }
        .accessibilityAction(named: "Open email") {
            onNavigate(.thread(threadID: commitment.thread_id))
        }
    }

    private func commitmentDetail(_ commitment: MxrCommitment) -> String {
        var parts = [commitment.direction == "yours" ? "You owe this" : "They owe this"]
        if let due = commitment.by_when {
            parts.append(commitment.date_unverified ? "maybe by \(MXDate.compact(due))" : "by \(MXDate.compact(due))")
        }
        return parts.joined(separator: " · ")
    }

    private func factGroup(_ facts: [(String, String)]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(facts, id: \.0) { fact in
                HStack(alignment: .firstTextBaseline) {
                    Text(fact.0)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                    Spacer(minLength: MXSpace.m)
                    Text(fact.1)
                        .mxFont(.body)
                        .monospacedDigit()
                        .foregroundStyle(theme.text1)
                        .multilineTextAlignment(.trailing)
                }
                .frame(minHeight: 36)
                .accessibilityElement(children: .combine)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.bottom, MXSpace.s)
    }

    private func numberFacts(_ profile: MxrSenderProfile) -> [(String, String)] {
        var facts: [(String, String)] = [
            ("Emails", "\(profile.totalMessages)"),
            ("From them", "\(profile.total_inbound)"),
            ("From you", "\(profile.total_outbound)")
        ]
        if profile.total_inbound > 0 {
            facts.append(("You replied", "\(profile.replied_count)"))
        }
        if let rate = profile.replyRate {
            facts.append(("Reply rate", rate.formatted(.percent.precision(.fractionLength(0)))))
        }
        facts.append(("Open threads", "\(profile.open_thread_count)"))
        if let cadence = profile.cadenceText {
            facts.append(("How often", cadence))
        }
        if let listID = profile.list_id, !listID.isEmpty {
            facts.append(("List", listID))
        }
        return facts
    }

    private func timelineFacts(_ profile: MxrSenderProfile) -> [(String, String)] {
        var facts: [(String, String)] = [
            ("First seen", MXDate.received(profile.first_seen_at)),
            ("Last seen", MXDate.received(profile.last_seen_at))
        ]
        if let inbound = profile.last_inbound_at {
            facts.append(("Last from them", MXDate.received(inbound)))
        }
        if let outbound = profile.last_outbound_at {
            facts.append(("Last from you", MXDate.received(outbound)))
        }
        return facts
    }

    private func storageFacts(_ profile: MxrSenderProfile) -> [(String, String)] {
        var facts: [(String, String)] = []
        if profile.inbound_storage_bytes > 0 {
            facts.append(("From them", bytes(profile.inbound_storage_bytes)))
        }
        if profile.outbound_storage_bytes > 0 {
            facts.append(("To them", bytes(profile.outbound_storage_bytes)))
        }
        if profile.attachment_count > 0 {
            facts.append(("Attachments", "\(profile.attachment_count) · \(bytes(profile.attachment_bytes))"))
        }
        return facts
    }

    private func bytes(_ value: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: value), countStyle: .file)
    }

    private func searchTheirMail() {
        store.pendingSearchQuery = "from:\(email)"
        onNavigate(.search)
    }

    private func load() async {
        isLoading = true
        defer {
            isLoading = false
            hasLoaded = true
        }
        if store.isSampleMode {
            profile = SampleSenders.profile(email: email, name: name)
            loadError = nil
            return
        }
        guard let account = resolvedAccountID else {
            loadError = "No account is connected on the server."
            return
        }
        do {
            profile = try await store.api.fetchSenderProfile(accountID: account, email: email)
            loadError = nil
        } catch {
            loadError = error.localizedDescription
        }
    }

    private func resolve(_ commitment: MxrCommitment) async {
        resolvingIDs.insert(commitment.id)
        defer { resolvingIDs.remove(commitment.id) }
        do {
            try await store.api.resolveCommitment(id: commitment.id)
            store.showToast(UndoToastState(message: "Resolved: \(commitment.what)", glyphName: MXGlyph.check.systemName, canUndo: false))
            await load()
        } catch {
            MXHaptics.shared.failure()
            store.showToast(UndoToastState(message: "Could not resolve this. \(error.localizedDescription)", glyphName: MXGlyph.warning.systemName, canUndo: false))
        }
    }
}
