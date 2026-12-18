import SwiftUI

public struct JobsView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    @State private var jobs: [MxrJob]?
    @State private var loadError: String?
    @State private var isLoading = false

    public init() {}

    private var pollInterval: Duration {
        (jobs ?? []).contains(where: \.isActive) ? .seconds(2) : .seconds(15)
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                SystemIntro("Long mail operations: progress, failures and undo ids.")
                if store.isSampleMode {
                    SystemSampleNotice()
                } else {
                    MXSkeletonList(isLoading: jobs == nil && loadError == nil, rowCount: 5, hasLead: false) {
                        content
                    }
                }
            }
            .padding(.bottom, MXSpace.xxl)
        }
        .background(theme.inkDesk.ignoresSafeArea())
        .mxInlineTitle("Jobs")
        .mxOfflineBanner(store.offlineBannerMessage)
        .refreshable { await load() }
        .task {
            guard !store.isSampleMode else { return }
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: pollInterval)
            }
        }
    }

    @ViewBuilder
    private var content: some View {
        if let jobs {
            if let loadError {
                errorLine(loadError)
            }
            if jobs.isEmpty {
                MXEmptyState(
                    title: "No background jobs",
                    next: "Bulk actions over many messages run here so you can watch them."
                )
            } else {
                MXHairline()
                ForEach(jobs) { job in
                    row(job)
                    MXHairline()
                }
            }
        } else if let loadError {
            MXErrorState(
                title: "Jobs did not load.",
                stillWorks: "Mail on this phone still works.",
                fixTitle: "Try again",
                onFix: { Task { await load() } },
                details: loadError
            )
        }
    }

    private func errorLine(_ message: String) -> some View {
        HStack(spacing: MXSpace.s) {
            MXIcon(.warning, size: .meta)
                .foregroundStyle(theme.danger)
            Text("Could not refresh. \(message)")
                .mxFont(.meta)
                .foregroundStyle(theme.danger)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.bottom, MXSpace.s)
    }

    private func statusTone(_ job: MxrJob) -> MXTone {
        switch job.status {
        case "running": .signal
        case "succeeded": .ok
        case "failed": .danger
        default: .faint
        }
    }

    private func row(_ job: MxrJob) -> some View {
        VStack(alignment: .leading, spacing: MXSpace.s) {
            HStack(alignment: .firstTextBaseline, spacing: MXSpace.s) {
                Text(job.title.prefix(1).uppercased() + job.title.dropFirst())
                    .mxFont(.bodyStrong)
                    .foregroundStyle(theme.text1)
                    .lineLimit(2)
                Spacer(minLength: MXSpace.s)
                Text(job.statusLabel)
                    .mxFont(.meta, weight: 600)
                    .foregroundStyle(statusTone(job).color(in: theme))
            }
            ProgressView(value: job.fraction)
                .tint(job.status == "failed" ? theme.danger : theme.signal)
                .accessibilityLabel("Progress")
                .accessibilityValue("\(Int((job.fraction * 100).rounded())) percent")
            Text(job.progressLine())
                .mxFont(.meta)
                .foregroundStyle(theme.text2)
                .fixedSize(horizontal: false, vertical: true)
            if let error = job.error, !error.isEmpty {
                Text(error)
                    .mxFont(.meta)
                    .foregroundStyle(theme.danger)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.m)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("jobs.row.\(job.job_id)")
    }

    private func load() async {
        guard !store.isSampleMode, !isLoading else { return }
        isLoading = true
        defer { isLoading = false }
        do {
            let fresh = try await store.api.fetchJobs()
            jobs = fresh.sorted { $0.started_at > $1.started_at }
            loadError = nil
        } catch is CancellationError {
            return
        } catch {
            loadError = SystemText.errorMessage(error)
        }
    }
}
