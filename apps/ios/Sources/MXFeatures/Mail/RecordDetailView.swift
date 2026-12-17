import SwiftUI

public struct RecordDetailView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    private let recordID: String
    private let onNavigate: (AppRoute) -> Void

    @State private var fetched: MxrRecordItem?
    @State private var isLoading = false
    @State private var loadError: String?
    @State private var copiedField: String?
    @State private var moveSenderRule: Bool?

    public init(recordID: String, onNavigate: @escaping (AppRoute) -> Void) {
        self.recordID = recordID
        self.onNavigate = onNavigate
    }

    private var record: MxrRecordItem? {
        if let fetched { return fetched }
        if let cached = store.recordsData?.records.first(where: { $0.id == recordID }) { return cached }
        if let sub = store.subscriptionsData?.subscriptions.first(where: { $0.record_id == recordID || $0.id == recordID }) {
            return store.recordsData?.records.first { $0.id == sub.record_id }
        }
        return nil
    }

    private var subscription: MxrRecordSubscription? {
        store.subscriptionsData?.subscriptions.first { $0.record_id == recordID || $0.id == recordID }
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if let record {
                    content(record)
                } else if let subscription {
                    subscriptionOnly(subscription)
                } else if let loadError {
                    MXErrorState(
                        title: "This record did not open.",
                        stillWorks: "The rest of Archive is still here.",
                        fixTitle: "Try again",
                        onFix: { Task { await load() } },
                        details: loadError
                    )
                } else {
                    ProgressView()
                        .tint(theme.text3)
                        .frame(maxWidth: .infinity, minHeight: 200)
                }
            }
            .padding(.bottom, 120)
        }
        .background(theme.inkLamp.ignoresSafeArea())
        .navigationTitle(record?.kind_label ?? subscription?.title ?? "Record")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            if let record {
                ToolbarItemGroup(placement: .bottomBar) {
                    if let threadID = record.thread_id {
                        Button {
                            onNavigate(.thread(threadID: threadID))
                        } label: {
                            Label("Open email", systemImage: MXGlyph.inbox.systemName)
                        }
                    }
                    Spacer()
                    ShareLink(item: exportText(record), subject: Text(title(record))) {
                        Label("Share", systemImage: MXGlyph.share.systemName)
                    }
                }
            }
        }
        .task { await load() }
        .sheet(item: Binding(
            get: { moveSenderRule.map { RecordMoveTarget(senderRule: $0) } },
            set: { moveSenderRule = $0?.senderRule }
        )) { target in
            if let record, let messageID = record.message_id {
                MoveToModeSheet(
                    messageID: messageID,
                    senderLabel: record.issuer ?? "this sender",
                    subjectLabel: title(record),
                    initialSenderRule: target.senderRule
                )
            }
        }
    }

    private func title(_ record: MxrRecordItem) -> String {
        record.issuer ?? record.title ?? record.kind_label
    }

    private func content(_ record: MxrRecordItem) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text(record.kind_label)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                Text(title(record))
                    .mxFont(.display)
                    .foregroundStyle(theme.text1)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
                if let subtitle = record.title, subtitle != record.issuer, !subtitle.isEmpty {
                    Text(subtitle)
                        .mxFont(.body)
                        .foregroundStyle(theme.text2)
                }
                if let stage = record.stage_line, !stage.isEmpty {
                    Text(stage)
                        .mxFont(.meta)
                        .foregroundStyle(theme.cue)
                }
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.readerTop)
            .padding(.bottom, MXSpace.l)

            MXHairline(strong: true)

            ForEach(fields(record)) { field in
                fieldRow(field)
                MXHairline()
                    .padding(.leading, MXSpace.pageX)
            }

            if let subscription {
                subscriptionLedger(subscription)
            }

            VStack(alignment: .leading, spacing: MXSpace.m) {
                if let threadID = record.thread_id {
                    MXSecondaryButton("Open email", glyph: .inbox) {
                        onNavigate(.thread(threadID: threadID))
                    }
                }
                MXWhyHereLine(
                    modeGlyph: .archive,
                    reason: MailText.reasonPhrase(record.why.isEmpty ? "it is a \(record.kind_label.lowercased()) to keep" : record.why),
                    status: record.checked ? "Checked" : "Not checked yet",
                    details: record.detail_line,
                    onMoveEmail: record.message_id == nil ? nil : { moveSenderRule = false },
                    onMoveSender: record.message_id == nil ? nil : { moveSenderRule = true }
                )
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.l)
        }
    }

    private func fields(_ record: MxrRecordItem) -> [MxrRecordField] {
        if !record.fields.isEmpty { return record.fields }
        var synthesized: [MxrRecordField] = []
        if let issuer = record.issuer {
            synthesized.append(MxrRecordField(field: "issuer", label: "Issuer", value: issuer, copy: issuer, checked: record.checked))
        }
        if let reference = record.reference {
            synthesized.append(MxrRecordField(field: "reference", label: record.reference_label, value: reference, copy: reference, checked: record.checked))
        }
        if let amount = record.amount {
            let plain = (Decimal(amount.minor) / 100).formatted(.number.precision(.fractionLength(2)).grouping(.never))
            synthesized.append(MxrRecordField(field: "amount", label: "Amount", value: amount.display, copy: plain, checked: record.checked))
        }
        if let date = record.date {
            let value = MXDate.long(date)
            synthesized.append(MxrRecordField(field: "date", label: "Date", value: value, copy: value, checked: record.checked))
        }
        return synthesized
    }

    private func fieldRow(_ field: MxrRecordField) -> some View {
        HStack(alignment: .center, spacing: MXSpace.m) {
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                Text(field.label)
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                Text(field.value)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                Text(provenance(field))
                    .mxFont(.meta)
                    .foregroundStyle(field.checked ? theme.text3 : theme.cue)
            }
            Spacer(minLength: MXSpace.s)
            Button {
                copy(field)
            } label: {
                MXIcon(copiedField == field.field ? .check : .copy, size: .row)
                    .foregroundStyle(copiedField == field.field ? theme.ok : theme.text2)
                    .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Copy \(field.label)")
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityElement(children: .combine)
    }

    private func provenance(_ field: MxrRecordField) -> String {
        let source = field.source_label.isEmpty ? "from the email" : field.source_label
        return field.checked ? source : "\(source) · unchecked"
    }

    private func subscriptionLedger(_ sub: MxrRecordSubscription) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            MXSectionHeader("CHARGES", detail: sub.cadence_label)
            if let amount = sub.amount {
                ledgerLine(label: "Last charge", date: sub.last_charge, value: amount.display, tone: .primary)
            }
            ForEach(Array(sub.price_changes.enumerated().reversed()), id: \.offset) { _, change in
                ledgerLine(label: "Price changed", date: change.date, value: "\(change.from.display) to \(change.to.display)", tone: .cue)
            }
            if let next = sub.next_expected, sub.status == "active" {
                ledgerLine(label: "Next renewal", date: next, value: sub.amount?.display ?? "", tone: .faint)
            }
            if let yearly = sub.yearly_cost {
                ledgerLine(label: "Per year", date: nil, value: yearly.display, tone: .secondary)
            }
        }
    }

    private func ledgerLine(label: String, date: Date?, value: String, tone: MXTone) -> some View {
        HStack(alignment: .firstTextBaseline) {
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                Text(label)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                if let date {
                    Text(MXDate.received(date))
                        .mxFont(.meta)
                        .foregroundStyle(theme.text3)
                }
            }
            Spacer()
            Text(value)
                .mxFont(.meta)
                .foregroundStyle(tone.color(in: theme))
        }
        .padding(.horizontal, MXSpace.pageX)
        .padding(.vertical, MXSpace.s)
        .accessibilityElement(children: .combine)
    }

    private func subscriptionOnly(_ sub: MxrRecordSubscription) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: MXSpace.xs) {
                Text("Subscription")
                    .mxFont(.meta)
                    .foregroundStyle(theme.text3)
                Text(sub.title.isEmpty ? sub.issuer : sub.title)
                    .mxFont(.display)
                    .foregroundStyle(theme.text1)
            }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.readerTop)
            subscriptionLedger(sub)
            if let threadID = sub.thread_id {
                MXSecondaryButton("Open email", glyph: .inbox) {
                    onNavigate(.thread(threadID: threadID))
                }
                .padding(.horizontal, MXSpace.pageX)
                .padding(.top, MXSpace.l)
            }
        }
    }

    private func copy(_ field: MxrRecordField) {
        UIPasteboard.general.string = field.copy.isEmpty ? field.value : field.copy
        MXHaptics.shared.codeCopied()
        copiedField = field.field
        let copied = field.field
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            if copiedField == copied { copiedField = nil }
        }
    }

    private func exportText(_ record: MxrRecordItem) -> String {
        var lines = ["\(record.kind_label): \(title(record))"]
        for field in fields(record) {
            lines.append("\(field.label): \(field.value)")
        }
        if let date = record.date {
            lines.append("Date: \(MXDate.long(date))")
        }
        return lines.joined(separator: "\n")
    }

    private func load() async {
        guard !store.isSampleMode else { return }
        isLoading = true
        defer { isLoading = false }
        do {
            fetched = try await store.api.fetchRecordDetail(recordID: recordID)
            loadError = nil
        } catch {
            if record == nil { loadError = error.localizedDescription }
        }
    }
}

private struct RecordMoveTarget: Identifiable {
    let senderRule: Bool
    var id: String { senderRule ? "sender" : "email" }
}
