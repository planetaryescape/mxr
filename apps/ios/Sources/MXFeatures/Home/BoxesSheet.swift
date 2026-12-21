import SwiftUI

public struct BoxesSheet: View {
    private struct Box: Identifiable {
        let id: String
        let title: String
        let glyph: MXGlyph
        let count: Int
        let route: AppRoute

        var identifier: String {
            id == "inbox" || InboxShortcut(rawValue: id) == nil
                ? "boxes.mailbox.\(id)"
                : "boxes.\(id)"
        }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.dismiss) private var dismiss
    @State private var editsLayout = false
    @State private var confirmsLeavingSample = false

    private let onNavigate: (AppRoute) -> Void
    private let onManageAccounts: () -> Void
    private let onSearch: (String) -> Void

    public init(
        onNavigate: @escaping (AppRoute) -> Void,
        onManageAccounts: @escaping () -> Void,
        onSearch: @escaping (String) -> Void
    ) {
        self.onNavigate = onNavigate
        self.onManageAccounts = onManageAccounts
        self.onSearch = onSearch
    }

    private func shortcut(_ item: InboxShortcut) -> Box {
        let badge: Int = switch item {
        case .people: store.messagesData?.your_turn.count ?? 0
        case .todo: (store.todosData?.now.count ?? 0) + Int(store.todosData?.catchup_count ?? 0)
        case .updates: store.updatesUnseenCount + store.updatesPendingSinceCount
        case .reading: store.tonightReading.count
        case .archive: 0
        case .arrivals: Int(store.arrivalsData?.total ?? 0)
        case .inbox: count(forMailbox: "inbox")
        }
        return Box(id: item.id, title: item.title, glyph: item.glyph, count: badge, route: item.route)
    }

    struct MailboxEntry {
        let id: String
        let title: String
        let glyph: MXGlyph
        let route: AppRoute
    }

    static func mailboxEntries(sidebar: MxrSidebarPayload?) -> [MailboxEntry] {
        let system = sidebar?.sections.first(where: { $0.id == "system" })?.items ?? []
        func labelID(_ id: String) -> String? {
            system.first(where: { $0.id == id && $0.lens.kind == "label" })?.lens.labelId
        }
        func systemLabel(_ id: String, title: String, glyph: MXGlyph) -> MailboxEntry? {
            labelID(id).map { MailboxEntry(id: id, title: title, glyph: glyph, route: .mailbox(lensKind: id, title: title, labelID: $0)) }
        }
        let entries: [MailboxEntry?] = [
            MailboxEntry(id: "inbox", title: "Inbox", glyph: .inbox, route: InboxShortcut.inbox.route),
            MailboxEntry(id: "starred", title: "Starred", glyph: .star, route: .mailbox(lensKind: "starred", title: "Starred", labelID: labelID("starred"))),
            MailboxEntry(id: "snoozed", title: "Snoozed", glyph: .snooze, route: .mailbox(lensKind: "snoozed", title: "Snoozed")),
            MailboxEntry(id: "reply_later", title: "Reply later", glyph: .replyLater, route: .mailbox(lensKind: "reply_later", title: "Reply later")),
            MailboxEntry(id: "drafts", title: "Drafts", glyph: .drafts, route: .mailbox(lensKind: "drafts", title: "Drafts")),
            systemLabel("sent", title: "Sent", glyph: .sent),
            MailboxEntry(id: "all_mail", title: "All mail", glyph: .allMail, route: .mailbox(lensKind: "all_mail", title: "All mail")),
            systemLabel("spam", title: "Spam", glyph: .block),
            systemLabel("trash", title: "Trash", glyph: .trash),
            MailboxEntry(id: "subscriptions", title: "Subscriptions", glyph: .subscriptions, route: .subscriptions)
        ]
        return entries.compactMap { $0 }
    }

    private var mailBoxes: [Box] {
        Self.mailboxEntries(sidebar: store.mailboxCache["inbox"]?.sidebar).map { entry in
            if entry.id == "inbox" {
                return shortcut(store.inboxLayout.firstMailbox)
            }
            return Box(id: entry.id, title: entry.title, glyph: entry.glyph, count: count(forMailbox: entry.id), route: entry.route)
        }
    }

    private func count(forMailbox id: String) -> Int {
        switch id {
        case "inbox": Int(store.mailboxCache["inbox"]?.mailbox.counts.unread ?? 0)
        case "snoozed": store.snoozed.count
        case "drafts": store.drafts.count
        default: 0
        }
    }

    private var moreBoxes: [Box] {
        [
            Box(id: "owed", title: "Owed", glyph: .owed, count: store.boxCount("owed"), route: .owed),
            Box(id: "focus", title: "Focus", glyph: .focus, count: 0, route: .focus),
            Box(id: "promises", title: "Promises", glyph: .promises, count: store.boxCount("promises"), route: .promises),
            Box(id: "deliveries", title: "Deliveries", glyph: .deliveries, count: store.boxCount("deliveries"), route: .deliveries),
            Box(id: "activity", title: "Activity", glyph: .activity, count: 0, route: .activity),
            Box(id: "analytics", title: "Analytics", glyph: .analytics, count: 0, route: .analytics)
        ]
    }

    private var userLabels: [MxrSidebarItem] {
        store.mailboxCache["inbox"]?.sidebar?.sections
            .first(where: { $0.id == "labels" })?.items ?? []
    }

    private var categories: [MxrSidebarItem] {
        (store.mailboxCache["inbox"]?.sidebar?.sections
            .first(where: { $0.id == "categories" })?.items ?? [])
            .filter { $0.lens.categoryId != nil }
    }

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if store.inboxLayout.showsModes {
                        LazyVGrid(
                            columns: Array(repeating: GridItem(.flexible(), spacing: MXSpace.m), count: typeSize.isAccessibilitySize ? 1 : 2),
                            spacing: MXSpace.m
                        ) {
                            ForEach(store.inboxLayout.tiles) { item in
                                tile(shortcut(item))
                            }
                        }
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.top, MXSpace.s)
                        askRow
                    }

                    HomeSectionTitle("Mailboxes")
                    HomeCard {
                        ForEach(Array(mailBoxes.enumerated()), id: \.element.id) { index, box in
                            listRow(glyph: box.glyph, title: box.title, count: box.count, showsDivider: index < mailBoxes.count - 1) {
                                onNavigate(box.route)
                            }
                            .accessibilityIdentifier(box.identifier)
                        }
                    }

                    if !store.inboxLayout.showsModes {
                        askRow
                    }

                    if !categories.isEmpty {
                        HomeSectionTitle("Categories")
                        HomeCard {
                            ForEach(Array(categories.enumerated()), id: \.element.id) { index, category in
                                listRow(
                                    glyph: .category,
                                    title: category.label,
                                    count: Int(category.unread),
                                    showsDivider: index < categories.count - 1
                                ) {
                                    onNavigate(.mailbox(
                                        lensKind: "category",
                                        title: category.label,
                                        labelID: category.lens.categoryId ?? category.id
                                    ))
                                }
                                .accessibilityIdentifier("boxes.category.\(category.id)")
                            }
                        }
                    }

                    HomeSectionTitle("More")
                    HomeCard {
                        ForEach(Array(moreBoxes.enumerated()), id: \.element.id) { index, box in
                            listRow(glyph: box.glyph, title: box.title, count: box.count, showsDivider: index < moreBoxes.count - 1) {
                                onNavigate(box.route)
                            }
                            .accessibilityIdentifier("boxes.\(box.id)")
                        }
                    }

                    if !userLabels.isEmpty {
                        HomeSectionTitle("Labels")
                        HomeCard {
                            ForEach(Array(userLabels.enumerated()), id: \.element.id) { index, label in
                                labelRow(label, showsDivider: index < userLabels.count - 1)
                            }
                        }
                    }

                    if !store.savedSearches.isEmpty {
                        HomeSectionTitle("Saved searches")
                        HomeCard {
                            ForEach(Array(store.savedSearches.enumerated()), id: \.element.id) { index, search in
                                listRow(
                                    glyph: .search,
                                    title: search.name,
                                    count: Int(search.unread_count ?? 0),
                                    showsDivider: index < store.savedSearches.count - 1
                                ) {
                                    onNavigate(.mailbox(
                                        lensKind: "saved_search",
                                        title: search.name,
                                        labelID: search.name
                                    ))
                                }
                                .accessibilityIdentifier("boxes.saved.\(search.name)")
                            }
                        }
                    }

                    HomeSectionTitle("You")
                    HomeCard {
                        listRow(glyph: .accounts, title: "Accounts", count: store.accounts.count, showsDivider: true, action: onManageAccounts)
                        listRow(glyph: .tune, title: "Rules", count: 0, showsDivider: true) {
                            onNavigate(.rules)
                        }
                        .accessibilityIdentifier("boxes.rules")
                        listRow(glyph: .settings, title: "Settings", count: 0, showsDivider: false) {
                            onNavigate(.settings)
                        }
                    }

                    if store.isSampleMode {
                        MXPrimaryButton("Connect your server", fullWidth: true) {
                            confirmsLeavingSample = true
                        }
                        .accessibilityIdentifier("boxes.connectServer")
                        .padding(.horizontal, MXSpace.pageX)
                        .padding(.top, MXSpace.xl)
                        .confirmationDialog("Leave sample mail?", isPresented: $confirmsLeavingSample, titleVisibility: .visible) {
                            Button("Leave and connect", role: .destructive) {
                                dismiss()
                                Task { await store.signOut() }
                            }
                            .accessibilityIdentifier("boxes.connectServer.confirm")
                            Button("Keep exploring", role: .cancel) {}
                        } message: {
                            Text("Changes you made to the sample mail are lost. You can try it again from the start screen.")
                        }
                    }
                }
                .padding(.bottom, MXSpace.xxl)
            }
            .background(theme.inkDesk.ignoresSafeArea())
            .navigationTitle("Boxes")
            .navigationBarTitleDisplayMode(.inline)
            .navigationDestination(isPresented: $editsLayout) {
                InboxLayoutView()
            }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Edit") { editsLayout = true }
                        .foregroundStyle(theme.signal)
                        .accessibilityLabel("Edit Boxes")
                        .accessibilityIdentifier("boxes.edit")
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(theme.signal)
                }
            }
        }
        .presentationDetents(typeSize.isAccessibilitySize || editsLayout ? [.large] : [.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(theme.inkDesk)
        .task { await store.loadBoxCounts() }
    }

    private var askRow: some View {
        HomeCard {
            listRow(glyph: .ask, title: "Ask", count: 0, showsDivider: false) {
                onNavigate(.ask())
            }
            .accessibilityIdentifier("boxes.ask")
        }
        .padding(.top, MXSpace.m)
    }

    private func tile(_ box: Box) -> some View {
        Button {
            onNavigate(box.route)
        } label: {
            VStack(alignment: .leading, spacing: MXSpace.s) {
                HStack {
                    HomeGlyphTile(glyph: box.glyph)
                    Spacer(minLength: 0)
                    if box.count > 0 {
                        Text(box.count, format: .number)
                            .mxFont(.title)
                            .monospacedDigit()
                            .foregroundStyle(theme.text1)
                            .lineLimit(1)
                            .minimumScaleFactor(0.7)
                            .contentTransition(.numericText(value: Double(box.count)))
                    }
                }
                Text(box.title)
                    .mxFont(.bodyStrong)
                    .foregroundStyle(theme.text1)
                    .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
            }
            .padding(MXSpace.m)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous)
                    .fill(theme.inkLamp)
            )
            .contentShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
        }
        .buttonStyle(.mxRow)
        .clipShape(RoundedRectangle(cornerRadius: MXRadius.card, style: .continuous))
        .accessibilityLabel(box.count > 0 ? "\(box.title), \(box.count)" : box.title)
        .accessibilityIdentifier(box.identifier)
    }

    private func listRow(glyph: MXGlyph, title: String, count: Int, showsDivider: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: MXSpace.m) {
                MXIcon(glyph, size: .row)
                    .foregroundStyle(theme.signal)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                Text(title)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                Spacer(minLength: MXSpace.s)
                if count > 0 {
                    Text("\(count)")
                        .mxFont(.meta)
                        .monospacedDigit()
                        .foregroundStyle(theme.text2)
                }
                MXIcon(.chevronRight, size: .meta)
                    .foregroundStyle(theme.text3)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, MXSpace.l)
            .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .overlay(alignment: .bottom) {
            if showsDivider {
                MXHairline()
                    .padding(.leading, MXSpace.l + 28 + MXSpace.m)
            }
        }
        .accessibilityLabel(count > 0 ? "\(title), \(count)" : title)
    }

    private func labelRow(_ label: MxrSidebarItem, showsDivider: Bool) -> some View {
        Button {
            onNavigate(.mailbox(
                lensKind: "label",
                title: label.label,
                labelID: label.lens.labelId ?? label.id,
                labelColor: label.color
            ))
        } label: {
            HStack(spacing: MXSpace.m) {
                MXLabelSquare(MailColor.label(label.color, fallback: theme.signal))
                    .frame(width: 28)
                Text(label.label)
                    .mxFont(.body)
                    .foregroundStyle(theme.text1)
                Spacer(minLength: MXSpace.s)
                if label.unread > 0 {
                    Text("\(label.unread)")
                        .mxFont(.meta)
                        .monospacedDigit()
                        .foregroundStyle(theme.text2)
                }
                MXIcon(.chevronRight, size: .meta)
                    .foregroundStyle(theme.text3)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, MXSpace.l)
            .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.mxRow)
        .overlay(alignment: .bottom) {
            if showsDivider {
                MXHairline()
                    .padding(.leading, MXSpace.l + 28 + MXSpace.m)
            }
        }
        .accessibilityLabel(label.unread > 0 ? "\(label.label), \(label.unread) unread" : label.label)
    }
}
