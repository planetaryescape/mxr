import SwiftUI

enum SemanticJob: Identifiable, Equatable {
    case enable
    case disable
    case backfill
    case reindex
    case install(MxrSemanticProfile)
    case use(MxrSemanticProfile)

    var id: String {
        switch self {
        case .enable: "enable"
        case .disable: "disable"
        case .backfill: "backfill"
        case .reindex: "reindex"
        case .install(let profile): "install-\(profile.rawValue)"
        case .use(let profile): "use-\(profile.rawValue)"
        }
    }

    var needsConfirmation: Bool { self != .disable }

    func title(_ snapshot: MxrSemanticSnapshot) -> String {
        switch self {
        case .enable: "Turn on semantic search?"
        case .disable: "Turn off semantic search"
        case .backfill: "Index the missing emails?"
        case .reindex: "Index every email again?"
        case .install(let profile): "Install \(profile.title)?"
        case .use(let profile): "Switch to \(profile.title)?"
        }
    }

    func confirmTitle(_ snapshot: MxrSemanticSnapshot) -> String {
        switch self {
        case .enable: "Turn on and index"
        case .disable: "Turn off"
        case .backfill: "Index missing emails"
        case .reindex: "Index again"
        case .install: "Install"
        case .use: "Switch"
        }
    }

    func message(_ snapshot: MxrSemanticSnapshot) -> String {
        let active = snapshot.activeRecord
        let total = active?.progress_total ?? 0
        let missing = total > (active?.progress_completed ?? 0) ? total - (active?.progress_completed ?? 0) : 0
        let profile = snapshot.activeTitle
        let background = "It runs in the background on the computer that runs mxr. Search keeps working."
        switch self {
        case .enable:
            let scope = total > 0 ? "\(Self.emails(total)) with \(profile)" : "your mail with \(profile)"
            return "mxr indexes \(scope) so search can match meaning. \(background)"
        case .disable:
            return "Search goes back to matching words only."
        case .backfill:
            let scope = missing > 0 ? "about \(Self.emails(missing))" : "any emails"
            return "mxr indexes \(scope) not indexed yet, with \(profile). \(background)"
        case .reindex:
            let scope = total > 0 ? Self.emails(total) : "every email"
            return "mxr indexes \(scope) again with \(profile). Use this when results look wrong. \(background)"
        case .install(let target):
            return "mxr downloads \(target.title) (\(target.rawValue)) and indexes your mail with it. Search keeps using \(profile) until you switch."
        case .use(let target):
            guard let record = snapshot.record(for: target), record.status != "ready" else {
                return "Search uses \(target.title) at once."
            }
            return "Search uses \(target.title) at once. It is \(record.progressLine.lowercased()), so results may miss emails until it finishes."
        }
    }

    func doneMessage() -> String {
        switch self {
        case .enable: "Semantic search is on. Indexing started."
        case .disable: "Semantic search is off."
        case .backfill: "Indexing the missing emails."
        case .reindex: "Indexing every email again."
        case .install(let profile): "Installing \(profile.title)."
        case .use(let profile): "Search now uses \(profile.title)."
        }
    }

    static func emails(_ count: UInt64) -> String {
        count == 1 ? "1 email" : "\(count.formatted()) emails"
    }
}

struct DiagnosticsSemanticSection: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    @State private var snapshot: MxrSemanticSnapshot?
    @State private var loadError: String?
    @State private var didLoad = false
    @State private var confirming: SemanticJob?
    @State private var running: SemanticJob?
    @State private var permission: MxrPermissionRequired?
    @State private var loadPermission: MxrPermissionRequired?

    var body: some View {
        MXSectionHeader("Semantic search")
        Group {
            if let snapshot {
                loaded(snapshot)
            } else if let loadPermission {
                PermissionNeededView(permission: loadPermission) { Task { await load() } }
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.vertical, MXSpace.s)
                    .accessibilityIdentifier("diagnostics.semantic.permission")
            } else if let loadError {
                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    Text("Did not load. \(loadError)")
                        .mxFont(.meta)
                        .foregroundStyle(theme.danger)
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Try again") { Task { await load() } }
                        .buttonStyle(MXQuietButtonStyle(tone: .signal))
                        .accessibilityIdentifier("diagnostics.semantic.retry")
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.s)
            } else if !didLoad {
                MXSkeletonList(isLoading: true, rowCount: 3, hasLead: false) { EmptyView() }
            }
        }
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(15))
            }
        }
        .permissionSheet($permission)
        .confirmationDialog(
            confirming.flatMap { job in snapshot.map { job.title($0) } } ?? "",
            isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
            titleVisibility: .visible,
            presenting: confirming
        ) { job in
            Button(snapshot.map { job.confirmTitle($0) } ?? "Go ahead") {
                Task { await run(job) }
            }
            .accessibilityIdentifier("diagnostics.semantic.confirm")
            Button("Cancel", role: .cancel) {}
        } message: { job in
            if let snapshot { Text(job.message(snapshot)) }
        }
    }

    @ViewBuilder
    private func loaded(_ snapshot: MxrSemanticSnapshot) -> some View {
        if let loadError {
            Text("Could not refresh. \(loadError)")
                .mxFont(.meta)
                .foregroundStyle(theme.danger)
                .padding(.horizontal, MXSpace.pageX)
        }
        HStack(spacing: MXSpace.m) {
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                Text("Match by meaning")
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                Text("Finds mail that means what you typed, not only the words.")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: MXSpace.s)
            if running == .enable || running == .disable {
                ProgressView().tint(theme.text2)
            }
            Toggle("Match by meaning", isOn: Binding(
                get: { snapshot.enabled },
                set: { value in ask(value ? .enable : .disable) }
            ))
            .labelsHidden()
            .tint(theme.signal)
            .disabled(running != nil)
            .accessibilityIdentifier("diagnostics.semantic.enabled")
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        SystemFactRow("Profile", snapshot.activeTitle)
        if let active = snapshot.activeRecord {
            SystemFactRow("Indexed", "\(active.progress_completed.formatted()) of \(active.progress_total.formatted())", tone: active.status == "error" ? .danger : .primary)
        }
        SystemFactRow("Queue", snapshot.in_flight > 0 ? "\(snapshot.queue_depth) waiting, \(snapshot.in_flight) running" : "\(snapshot.queue_depth) waiting")
        if let powerSavingLine = snapshot.powerSavingLine {
            SystemFactRow("Indexing", powerSavingLine)
        }
        HStack(spacing: MXSpace.s) {
            jobButton(.backfill, title: "Index missing", identifier: "diagnostics.semantic.backfill")
            jobButton(.reindex, title: "Index again", identifier: "diagnostics.semantic.reindex")
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        ForEach(MxrSemanticProfile.allCases) { profile in
            profileRow(profile, snapshot: snapshot)
        }
    }

    private func jobButton(_ job: SemanticJob, title: String, identifier: String) -> some View {
        Button {
            ask(job)
        } label: {
            HStack(spacing: MXSpace.xs) {
                if running == job { ProgressView().tint(theme.text2) }
                Text(title)
            }
        }
        .buttonStyle(MXSecondaryButtonStyle(fullWidth: true))
        .disabled(running != nil)
        .accessibilityIdentifier(identifier)
    }

    private func profileRow(_ profile: MxrSemanticProfile, snapshot: MxrSemanticSnapshot) -> some View {
        let record = snapshot.record(for: profile)
        let isActive = snapshot.active_profile == profile.rawValue
        return HStack(alignment: .center, spacing: MXSpace.m) {
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                Text(profile.title)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                Text(profile.rawValue)
                    .mxFont(.meta, mono: true)
                    .foregroundStyle(theme.text3)
                Text(record?.progressLine ?? "Not installed")
                    .mxFont(.meta)
                    .foregroundStyle(record?.status == "error" ? theme.danger : theme.text2)
                if let error = record?.last_error {
                    Text(error)
                        .mxFont(.meta)
                        .foregroundStyle(theme.danger)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: MXSpace.s)
            if running == .install(profile) || running == .use(profile) {
                ProgressView().tint(theme.text2)
            } else if isActive {
                Text("In use")
                    .mxFont(.meta, weight: 600)
                    .foregroundStyle(theme.ok)
            } else if record == nil || record?.status == "error" {
                Button("Install") { ask(.install(profile)) }
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    .disabled(running != nil)
                    .accessibilityIdentifier("diagnostics.semantic.install.\(profile.rawValue)")
            } else {
                Button("Use") { ask(.use(profile)) }
                    .buttonStyle(MXQuietButtonStyle(tone: .signal))
                    .disabled(running != nil)
                    .accessibilityIdentifier("diagnostics.semantic.use.\(profile.rawValue)")
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityElement(children: .contain)
    }

    private func ask(_ job: SemanticJob) {
        guard running == nil else { return }
        guard store.hasCapability(MxrRemoteCapability.admin) else {
            permission = store.permissionNeeded(MxrRemoteCapability.admin)
            return
        }
        if job.needsConfirmation {
            confirming = job
        } else {
            Task { await run(job) }
        }
    }

    private func run(_ job: SemanticJob) async {
        confirming = nil
        running = job
        defer { running = nil }
        let api = store.api
        do {
            switch job {
            case .enable: try await api.setSemanticEnabled(true)
            case .disable: try await api.setSemanticEnabled(false)
            case .backfill: try await api.backfillSemantic()
            case .reindex: try await api.reindexSemantic()
            case .install(let profile): try await api.installSemanticProfile(profile)
            case .use(let profile): try await api.useSemanticProfile(profile)
            }
            MXHaptics.shared.screeningChoice()
            store.showToast(UndoToastState(message: job.doneMessage(), glyphName: MXGlyph.check.systemName, canUndo: false))
        } catch {
            MXHaptics.shared.failure()
            if let needed = MxrPermissionRequired.from(error) {
                permission = needed
                await load()
                return
            }
            store.showToast(UndoToastState(
                message: "Could not do that. \(SystemText.errorMessage(error))",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
        await load()
    }

    private func load() async {
        do {
            snapshot = try await store.api.fetchSemanticSnapshot()
            loadError = nil
            loadPermission = nil
        } catch is CancellationError {
            return
        } catch {
            loadPermission = MxrPermissionRequired.from(error)
            loadError = SystemText.errorMessage(error)
        }
        didLoad = true
    }
}
