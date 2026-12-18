import SwiftUI
import UIKit

public struct DiagnosticsView: View {
    enum Tab: String, CaseIterable, Hashable {
        case overview
        case logs
        case events
        case activity

        var title: String {
            switch self {
            case .overview: "Overview"
            case .logs: "Logs"
            case .events: "Events"
            case .activity: "Activity"
            }
        }
    }

    private struct SharedReport: Identifiable {
        let id = UUID()
        let content: String
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    @State private var tab: Tab = .overview
    @State private var sharedReport: SharedReport?
    @State private var isFetchingReport = false

    public init() {}

    public var body: some View {
        VStack(spacing: 0) {
            MXSegmentedControl(selection: $tab, segments: Tab.allCases.map { MXSegment($0, title: $0.title) })
                .accessibilityLabel("Diagnostics section")
                .accessibilityIdentifier("diagnostics.tab.\(tab.rawValue)")
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.s)
            if store.isSampleMode {
                ScrollView { SystemSampleNotice() }
            } else {
                switch tab {
                case .overview: DiagnosticsOverview()
                case .logs: DiagnosticsLogs()
                case .events: DiagnosticsEvents()
                case .activity: ActivityView(embedded: true)
                }
            }
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle("Diagnostics")
        .mxOfflineBanner(store.offlineBannerMessage)
        .toolbar {
            if !store.isSampleMode {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Button {
                            Task { await fetchReport(share: true) }
                        } label: {
                            Label("Share bug report", systemImage: MXGlyph.share.systemName)
                        }
                        Button {
                            Task { await fetchReport(share: false) }
                        } label: {
                            Label("Copy bug report", systemImage: MXGlyph.copy.systemName)
                        }
                    } label: {
                        if isFetchingReport {
                            ProgressView().tint(theme.text2)
                                .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                        } else {
                            MXIcon(.share, size: .toolbar)
                                .foregroundStyle(theme.text2)
                                .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                        }
                    }
                    .disabled(isFetchingReport)
                    .accessibilityLabel("Bug report")
                    .accessibilityIdentifier("diagnostics.share")
                }
            }
        }
        .sheet(item: $sharedReport) { report in
            MailShareSheet(items: [report.content])
        }
    }

    private func fetchReport(share: Bool) async {
        isFetchingReport = true
        defer { isFetchingReport = false }
        do {
            let content = try await store.api.fetchBugReport()
            if share {
                sharedReport = SharedReport(content: content)
            } else {
                UIPasteboard.general.string = content
                store.showToast(UndoToastState(message: "Bug report copied", glyphName: MXGlyph.copy.systemName, canUndo: false))
            }
        } catch {
            MXHaptics.shared.failure()
            store.showToast(UndoToastState(
                message: "Could not make the bug report. \(SystemText.errorMessage(error))",
                glyphName: MXGlyph.warning.systemName,
                canUndo: false
            ))
        }
    }
}

private struct DiagnosticsOverview: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    @State private var status: MxrAdminStatusFull?
    @State private var report: MxrAdminDoctorReport?
    @State private var statusError: String?
    @State private var reportError: String?
    @State private var didLoad = false

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                SystemIntro("Server health, sync, semantic search and the doctor's findings.")
                MXSkeletonList(isLoading: !didLoad, rowCount: 6, hasLead: false) {
                    if status == nil && report == nil, let statusError {
                        MXErrorState(
                            title: "Diagnostics did not load.",
                            stillWorks: "Mail on this phone still works.",
                            fixTitle: "Try again",
                            onFix: { Task { await load() } },
                            details: statusError
                        )
                    } else {
                        daemonSection
                        syncSection
                        featureSection
                        DiagnosticsSemanticSection()
                        doctorSection
                    }
                }
            }
            .padding(.bottom, MXSpace.xxl)
        }
        .refreshable { await load() }
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(10))
            }
        }
    }

    @ViewBuilder
    private var daemonSection: some View {
        MXSectionHeader("Server")
        if let status {
            SystemFactRow("Version", status.daemon_version ?? "Unknown")
            SystemFactRow("Uptime", MxrAdminStatusFull.uptimeText(status.uptime_secs))
            SystemFactRow("Messages", status.total_messages.formatted())
            SystemFactRow("Protocol", status.protocol_version.map(String.init) ?? "Unknown")
            SystemFactRow("Health", status.healthLabel, tone: status.repair_required ? .danger : (status.degraded ? .cue : .ok))
            SystemFactRow("Process", status.daemon_pid.map(String.init) ?? "Unknown")
        } else if let statusError {
            sectionError(statusError)
        }
    }

    @ViewBuilder
    private var syncSection: some View {
        if let status {
            MXSectionHeader("Sync")
            if status.sync_statuses.isEmpty {
                emptyLine("No accounts are syncing.")
            } else {
                ForEach(status.sync_statuses) { sync in
                    HStack(alignment: .firstTextBaseline, spacing: MXSpace.m) {
                        VStack(alignment: .leading, spacing: MXSpace.xxs) {
                            Text(sync.account_name)
                                .mxFont(.bodyStrong)
                                .foregroundStyle(theme.text1)
                            Text(sync.detailLine())
                                .mxFont(.meta)
                                .foregroundStyle(sync.last_error == nil ? theme.text2 : theme.danger)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: MXSpace.s)
                        Text(sync.stateLabel)
                            .mxFont(.meta, weight: 600)
                            .foregroundStyle(sync.sync_in_progress ? theme.signal : (sync.healthy ? theme.ok : theme.danger))
                    }
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.vertical, MXSpace.s)
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    @ViewBuilder
    private var featureSection: some View {
        if let status {
            MXSectionHeader("Features")
            let entries = status.feature_health?.entries ?? []
            if entries.isEmpty {
                emptyLine("No feature health reported.")
            } else {
                ForEach(entries) { entry in
                    VStack(alignment: .leading, spacing: MXSpace.xxs) {
                        HStack {
                            Text(entry.title)
                                .mxFont(.body)
                                .foregroundStyle(theme.text1)
                            Spacer(minLength: MXSpace.s)
                            Text(entry.health.label)
                                .mxFont(.meta, weight: 600)
                                .foregroundStyle(tone(entry.health).color(in: theme))
                        }
                        if let reason = entry.health.reason {
                            Text(reason)
                                .mxFont(.meta)
                                .foregroundStyle(theme.text2)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    .padding(.horizontal, MXSpace.pageX)
                    .padding(.vertical, MXSpace.s)
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    @ViewBuilder
    private var doctorSection: some View {
        MXSectionHeader("Doctor")
        if let report {
            SystemFactRow("Result", report.healthClassLabel, tone: report.healthy ? .ok : (report.repair_required ? .danger : .cue))
            SystemFactRow("Findings", report.findings.isEmpty ? "None" : (report.findings.count == 1 ? "1 finding" : "\(report.findings.count) findings"))
            SystemFactRow("Database", report.database_exists ? SystemText.bytes(report.database_size_bytes) : "Missing", tone: report.database_exists ? .primary : .danger)
            SystemFactRow("Index", report.index_exists ? "Present, \(SystemText.bytes(report.index_size_bytes))" : "Missing", tone: report.index_exists ? .primary : .danger)
            SystemFactRow("Logs", SystemText.bytes(report.log_size_bytes))
            ForEach(report.findings) { finding in
                findingRow(finding)
            }
            if !report.recommended_next_steps.isEmpty {
                VStack(alignment: .leading, spacing: MXSpace.xs) {
                    Text("NEXT STEPS")
                        .mxFont(.eyebrow)
                        .foregroundStyle(theme.text3)
                    ForEach(Array(report.recommended_next_steps.enumerated()), id: \.offset) { _, step in
                        Text(step)
                            .mxFont(.meta, mono: true)
                            .foregroundStyle(theme.text2)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.vertical, MXSpace.s)
            }
        } else if let reportError {
            sectionError(reportError)
        }
    }

    private func findingRow(_ finding: MxrAdminDoctorFinding) -> some View {
        HStack(alignment: .top, spacing: MXSpace.s) {
            MXIcon(finding.severity == "info" ? .seen : .warning, size: .meta)
                .foregroundStyle(severityTone(finding.severity).color(in: theme))
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                Text(finding.message)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                ForEach(Array(finding.remediation.enumerated()), id: \.offset) { _, line in
                    Text(line)
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text2)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
    }

    private func sectionError(_ message: String) -> some View {
        Text("Did not load. \(message)")
            .mxFont(.meta)
            .foregroundStyle(theme.danger)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.s)
    }

    private func emptyLine(_ text: String) -> some View {
        Text(text)
            .mxFont(.body)
            .foregroundStyle(theme.text2)
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.s)
    }

    private func tone(_ health: MxrAdminFeatureHealth) -> MXTone {
        switch health {
        case .healthy: .ok
        case .degraded: .cue
        case .disabled, .unknown: .faint
        }
    }

    private func severityTone(_ severity: String) -> MXTone {
        switch severity {
        case "error": .danger
        case "warning": .cue
        default: .faint
        }
    }

    private func load() async {
        let api = store.api
        async let statusTask = api.fetchAdminStatusFull()
        async let reportTask = api.fetchDoctorReport()
        do {
            status = try await statusTask
            statusError = nil
        } catch is CancellationError {
            return
        } catch {
            statusError = SystemText.errorMessage(error)
        }
        do {
            report = try await reportTask
            reportError = nil
        } catch is CancellationError {
            return
        } catch {
            reportError = SystemText.errorMessage(error)
        }
        didLoad = true
    }
}

private struct DiagnosticsLogs: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    @State private var level = ""
    @State private var search = ""
    @State private var submittedSearch = ""
    @State private var lines: [MxrAdminLogLine]?
    @State private var loadError: String?
    @State private var isLoading = false
    @State private var follows = true

    private let levels: [(String, String)] = [
        ("", "All levels"),
        ("trace", "Trace"),
        ("debug", "Debug"),
        ("info", "Info"),
        ("warn", "Warn"),
        ("error", "Error")
    ]

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                controls
                MXSkeletonList(isLoading: lines == nil && loadError == nil, rowCount: 8, hasLead: false) {
                    if let lines {
                        if let loadError {
                            Text("Could not refresh. \(loadError)")
                                .mxFont(.meta)
                                .foregroundStyle(theme.danger)
                                .padding(.horizontal, MXSpace.pageX)
                        }
                        if lines.isEmpty {
                            MXEmptyState(title: "No log lines match.", next: "Try another level or clear the search.")
                        } else {
                            ForEach(lines) { line in
                                logRow(line)
                                MXHairline()
                            }
                        }
                    } else if let loadError {
                        MXErrorState(
                            title: "Logs did not load.",
                            fixTitle: "Try again",
                            onFix: { Task { await load() } },
                            details: loadError
                        )
                    }
                }
            }
            .padding(.bottom, MXSpace.xxl)
        }
        .refreshable { await load() }
        .task(id: "\(level)|\(submittedSearch)|\(follows)") {
            await load()
            while follows && !Task.isCancelled {
                try? await Task.sleep(for: .seconds(3))
                guard !Task.isCancelled else { return }
                await load()
            }
        }
    }

    private var controls: some View {
        VStack(alignment: .leading, spacing: MXSpace.xs) {
            HStack(spacing: MXSpace.s) {
                filterControls
            }
            HStack(spacing: MXSpace.s) {
                MXFilterChip(follows ? "Live" : "Paused", isOn: follows, glyph: follows ? .pause : .resume) {
                    follows.toggle()
                }
                .accessibilityLabel(follows ? "Pause live logs" : "Follow live logs")
                .accessibilityIdentifier("diagnostics.logs.follow")
                Text(followLine)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
    }

    private var followLine: String {
        let count = lines?.count ?? 0
        let shown = count == 1 ? "1 line" : "\(count) lines"
        return follows ? "\(shown) · refreshing every 3s" : "\(shown) · paused"
    }

    @ViewBuilder
    private var filterControls: some View {
        Menu {
            ForEach(levels, id: \.0) { value, title in
                Button {
                    level = value
                } label: {
                    if level == value {
                        Label(title, systemImage: MXGlyph.check.systemName)
                    } else {
                        Text(title)
                    }
                }
            }
        } label: {
            MXFilterChipLabel(title: levels.first { $0.0 == level }?.1 ?? "All levels", isOn: !level.isEmpty, glyph: .tune)
        }
        .accessibilityIdentifier("diagnostics.logs.level")
        TextField("Search log lines", text: $search)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .submitLabel(.search)
            .onSubmit { submittedSearch = search.trimmingCharacters(in: .whitespacesAndNewlines) }
            .mxFont(.body)
            .foregroundStyle(theme.text1)
            .padding(.horizontal, MXSpace.m)
            .frame(minHeight: MXHit.min)
            .background(theme.inkFill, in: RoundedRectangle(cornerRadius: MXRadius.control, style: .continuous))
            .accessibilityIdentifier("diagnostics.logs.search")
        Button {
            Task { await load() }
        } label: {
            MXIcon(.retry, size: .row)
                .foregroundStyle(theme.signal)
                .frame(width: MXHit.min, height: MXHit.min)
        }
        .buttonStyle(.plain)
        .disabled(isLoading)
        .accessibilityLabel("Refresh logs")
    }

    private func logRow(_ line: MxrAdminLogLine) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.xxs) {
            if line.timestamp != nil || line.level != nil {
                HStack(spacing: MXSpace.s) {
                    if let level = line.level {
                        Text(level)
                            .mxFont(.meta, weight: 600, mono: true)
                            .foregroundStyle(levelColor(level))
                    }
                    if let timestamp = line.timestamp {
                        Text(timestamp)
                            .mxFont(.meta, mono: true)
                            .foregroundStyle(theme.text3)
                            .lineLimit(1)
                    }
                }
            }
            Text(line.message)
                .mxFont(.meta, mono: true)
                .foregroundStyle(theme.text1)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func levelColor(_ level: String) -> Color {
        switch level {
        case "ERROR": theme.danger
        case "WARN", "WARNING": theme.cue
        default: theme.text2
        }
    }

    private func load() async {
        guard !isLoading else { return }
        isLoading = true
        defer { isLoading = false }
        do {
            let raw = try await store.api.fetchLogLines(limit: 200, level: level, search: submittedSearch)
            lines = raw.enumerated().map { MxrAdminLogLine.parse($0.element, index: $0.offset) }
            loadError = nil
        } catch is CancellationError {
            return
        } catch {
            loadError = SystemText.errorMessage(error)
        }
    }
}

private struct DiagnosticsEvents: View {
    enum Window: String, CaseIterable, Hashable {
        case hour
        case day
        case week
        case month
        case all

        var title: String {
            switch self {
            case .hour: "Last hour"
            case .day: "Last 24 hours"
            case .week: "Last 7 days"
            case .month: "Last 30 days"
            case .all: "All time"
            }
        }

        var seconds: Int64? {
            switch self {
            case .hour: 3_600
            case .day: 86_400
            case .week: 604_800
            case .month: 2_592_000
            case .all: nil
            }
        }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    @State private var window: Window = .day
    @State private var level = ""
    @State private var category = ""
    @State private var categories: [String] = []
    @State private var page = 0
    @State private var entries: [MxrAdminEventEntry]?
    @State private var loadError: String?
    @State private var expanded: Set<String> = []
    @State private var isLoading = false

    private let pageSize = 50

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                controls
                MXSkeletonList(isLoading: entries == nil && loadError == nil, rowCount: 8, hasLead: false) {
                    if let entries {
                        if let loadError {
                            Text("Could not refresh. \(loadError)")
                                .mxFont(.meta)
                                .foregroundStyle(theme.danger)
                                .padding(.horizontal, MXSpace.pageX)
                        }
                        if entries.isEmpty {
                            MXEmptyState(title: "No events match.", next: "Try a wider window or another level.")
                        } else {
                            ForEach(entries) { entry in
                                eventRow(entry)
                                MXHairline()
                            }
                        }
                        pager(count: entries.count)
                    } else if let loadError {
                        MXErrorState(
                            title: "Events did not load.",
                            fixTitle: "Try again",
                            onFix: { Task { await load() } },
                            details: loadError
                        )
                    }
                }
            }
            .padding(.bottom, MXSpace.xxl)
        }
        .refreshable {
            await load()
            await loadCategories()
        }
        .task(id: "\(window.rawValue)|\(level)|\(category)|\(page)") { await load() }
        .task { await loadCategories() }
    }

    private var controls: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            filterChips
        }
    }

    private var filterChips: some View {
        HStack(spacing: MXSpace.s) {
            Menu {
                ForEach(Window.allCases, id: \.self) { option in
                    Button {
                        window = option
                        page = 0
                    } label: {
                        if window == option {
                            Label(option.title, systemImage: MXGlyph.check.systemName)
                        } else {
                            Text(option.title)
                        }
                    }
                }
            } label: {
                MXFilterChipLabel(title: window.title, isOn: true, glyph: .calendar)
            }
            .accessibilityIdentifier("diagnostics.events.window")
            Menu {
                ForEach([("", "All levels"), ("info", "Info"), ("warn", "Warn"), ("error", "Error")], id: \.0) { value, title in
                    Button {
                        level = value
                        page = 0
                    } label: {
                        if level == value {
                            Label(title, systemImage: MXGlyph.check.systemName)
                        } else {
                            Text(title)
                        }
                    }
                }
            } label: {
                MXFilterChipLabel(title: level.isEmpty ? "All levels" : level.capitalized, isOn: !level.isEmpty, glyph: .tune)
            }
            .accessibilityIdentifier("diagnostics.events.level")
            Menu {
                Button {
                    category = ""
                    page = 0
                } label: {
                    if category.isEmpty {
                        Label("All categories", systemImage: MXGlyph.check.systemName)
                    } else {
                        Text("All categories")
                    }
                }
                ForEach(categoryChoices, id: \.self) { value in
                    Button {
                        category = value
                        page = 0
                    } label: {
                        if category == value {
                            Label(value, systemImage: MXGlyph.check.systemName)
                        } else {
                            Text(value)
                        }
                    }
                }
            } label: {
                MXFilterChipLabel(title: category.isEmpty ? "All categories" : category, isOn: !category.isEmpty, glyph: .category)
            }
            .accessibilityIdentifier("diagnostics.events.category")
            Spacer(minLength: 0)
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
    }

    private var categoryChoices: [String] {
        if category.isEmpty || categories.contains(category) { return categories }
        return [category] + categories
    }

    private func loadCategories() async {
        do {
            categories = try await store.api.fetchEventCategories().sorted()
        } catch {
            categories = []
        }
    }

    private func eventRow(_ entry: MxrAdminEventEntry) -> some View {
        let isOpen = expanded.contains(entry.id)
        let hasDetails = !(entry.details ?? "").isEmpty
        return Button {
            guard hasDetails else { return }
            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                if isOpen { expanded.remove(entry.id) } else { expanded.insert(entry.id) }
            }
        } label: {
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                HStack(spacing: MXSpace.s) {
                    Text(entry.level.uppercased())
                        .mxFont(.meta, weight: 600, mono: true)
                        .foregroundStyle(levelColor(entry.level))
                    Text(entry.category)
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text2)
                        .lineLimit(1)
                    Spacer(minLength: MXSpace.s)
                    MXRowTime(MXDate.received(entry.date))
                }
                Text(entry.summary)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
                if isOpen, let details = entry.details {
                    Text(details)
                        .mxFont(.meta, mono: true)
                        .foregroundStyle(theme.text2)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                        .transition(.opacity)
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.vertical, MXSpace.s)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .accessibilityHint(hasDetails ? (isOpen ? "Hides details" : "Shows details") : "")
    }

    private func pager(count: Int) -> some View {
        HStack {
            Button("Newer") { page -= 1 }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
                .disabled(page == 0 || isLoading)
            Spacer()
            Text("Page \(page + 1)")
                .mxFont(.meta)
                .foregroundStyle(theme.text3)
            Spacer()
            Button("Older") { page += 1 }
                .buttonStyle(MXQuietButtonStyle(tone: .signal))
                .disabled(count < pageSize || isLoading)
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
    }

    private func levelColor(_ level: String) -> Color {
        switch level.lowercased() {
        case "error": theme.danger
        case "warn", "warning": theme.cue
        default: theme.text3
        }
    }

    private func load() async {
        isLoading = true
        defer { isLoading = false }
        let since = window.seconds.map { Int64(Date().timeIntervalSince1970) - $0 }
        do {
            entries = try await store.api.fetchEvents(limit: pageSize, offset: page * pageSize, level: level, category: category, since: since)
            loadError = nil
        } catch is CancellationError {
            return
        } catch {
            loadError = SystemText.errorMessage(error)
        }
    }
}
