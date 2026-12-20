import SwiftUI

struct MailThreadRowModel: Identifiable {
    let id: String
    let threadID: String?
    let accountID: String
    let primary: String
    let secondary: String?
    let preview: String?
    let date: Date
    let unread: Bool
    let starred: Bool
    let hasAttachments: Bool
    let count: Int?
    let messageIDs: [String]
    let latestMessageID: String?
    let starredMessageIDs: [String]
    let avatarName: String
    let trailText: String?
    let trailTone: MXTone

    init(
        id: String,
        threadID: String?,
        accountID: String,
        primary: String,
        secondary: String?,
        preview: String? = nil,
        date: Date,
        unread: Bool = false,
        starred: Bool = false,
        hasAttachments: Bool = false,
        count: Int? = nil,
        messageIDs: [String] = [],
        latestMessageID: String? = nil,
        starredMessageIDs: [String] = [],
        avatarName: String,
        trailText: String? = nil,
        trailTone: MXTone = .faint
    ) {
        self.id = id
        self.threadID = threadID
        self.accountID = accountID
        self.primary = primary
        self.secondary = secondary
        self.preview = preview
        self.date = date
        self.unread = unread
        self.starred = starred
        self.hasAttachments = hasAttachments
        self.count = count
        self.messageIDs = messageIDs
        self.latestMessageID = latestMessageID ?? messageIDs.last
        self.starredMessageIDs = starredMessageIDs
        self.avatarName = avatarName
        self.trailText = trailText
        self.trailTone = trailTone
    }

    var starTargets: [String] {
        if starred { return starredMessageIDs.isEmpty ? messageIDs : starredMessageIDs }
        return latestMessageID.map { [$0] } ?? []
    }

    func with(unread: Bool? = nil, starred: Bool? = nil) -> MailThreadRowModel {
        MailThreadRowModel(
            id: id,
            threadID: threadID,
            accountID: accountID,
            primary: primary,
            secondary: secondary,
            preview: preview,
            date: date,
            unread: unread ?? self.unread,
            starred: starred ?? self.starred,
            hasAttachments: hasAttachments,
            count: count,
            messageIDs: messageIDs,
            latestMessageID: latestMessageID,
            starredMessageIDs: starred.map { $0 ? starTargets : [] } ?? starredMessageIDs,
            avatarName: avatarName,
            trailText: trailText,
            trailTone: trailTone
        )
    }

    var accessibilityText: String {
        var parts = [primary]
        parts.append(unread ? "Unread" : "Read")
        if starred { parts.append("Starred") }
        if let secondary, !secondary.isEmpty { parts.append(secondary) }
        if let preview { parts.append(preview) }
        if hasAttachments { parts.append("Has attachments") }
        parts.append(trailText ?? MXDate.received(date))
        return Self.sentences(parts)
    }

    static func sentences(_ parts: [String]) -> String {
        parts.reduce("") { text, part in
            guard !text.isEmpty else { return part }
            let ended = text.last.map { ".?!".contains($0) } ?? false
            return text + (ended ? " " : ". ") + part
        }
    }
}

struct MailThreadRowView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    let model: MailThreadRowModel
    let isLit: Bool
    let isEditing: Bool
    let isSelected: Bool
    let leading: MXSwipeEdge?
    let trailing: MXSwipeEdge?
    let onTap: () -> Void
    var isInbox = false
    var onStar: (() -> Void)?
    var onSelect: (() -> Void)?

    var body: some View {
        MXSwipeRow(
            id: model.id,
            leading: isEditing ? nil : leading,
            trailing: isEditing ? nil : trailing
        ) {
            Group {
                if isInbox {
                    InboxConversationRow(
                        model: model,
                        isLit: isLit,
                        isEditing: isEditing,
                        isSelected: isSelected,
                        onOpen: onTap,
                        onStar: onStar,
                        onSelect: onSelect
                    )
                } else {
                    Button(action: onTap) {
                        MXRow(
                            primary: model.primary,
                            secondary: model.secondary,
                            isUnread: model.unread,
                            isLit: isLit,
                            isSelected: isSelected,
                            count: model.count,
                            accessibilityLabel: model.accessibilityText
                        ) {
                            lead
                        } trail: {
                            trail
                        }
                    }
                    .buttonStyle(.mxRow)
                }
            }
            .contextMenu {
                if !isEditing {
                    MXSwipeActionButtons(leading: leading, trailing: trailing)
                }
            }
        }
    }

    @ViewBuilder
    private var lead: some View {
        if isEditing {
            MXIcon(isSelected ? .checkboxChecked : .checkbox, size: .toolbar)
                .foregroundStyle(isSelected ? theme.signal : theme.text3)
                .frame(width: MXSize.checkbox + 8, height: MXSize.checkbox + 8)
        } else {
            MXAvatar(name: model.avatarName)
        }
    }

    private var trail: some View {
        HStack(alignment: .firstTextBaseline, spacing: MXSpace.xs) {
            if model.hasAttachments {
                MXIcon(.attachment, size: .meta)
                    .foregroundStyle(theme.text3)
            }
            if model.starred {
                MXIcon(.starred, size: .meta)
                    .foregroundStyle(theme.star)
            }
            if store.isMixingAccounts {
                MXAccountMark(
                    tag: store.accountTag(for: model.accountID),
                    slot: store.accountSlot(for: model.accountID)
                )
            }
            MXRowTime(model.trailText ?? MXDate.compact(model.date), tone: model.trailTone)
        }
    }
}

extension MailThreadRowModel {
    static func inboxPreview(_ snippet: String, subject: String, sender: String = "") -> String? {
        let lines = snippet.split(whereSeparator: \.isNewline)
        let text = lines.first?.trimmingCharacters(in: .whitespaces) == subject ? lines.dropFirst() : lines[...]
        var preview = text.flatMap { $0.split(whereSeparator: \.isWhitespace) }.joined(separator: " ")
        guard !preview.isEmpty, preview != subject else { return nil }
        if !sender.isEmpty, subject.hasPrefix(sender + ": "), preview.hasPrefix(sender + " ") {
            preview.removeFirst(sender.count + 1)
        }
        let punctuation = CharacterSet(charactersIn: ".!?…:")
        let words = preview.split(separator: " ")
        guard let stop = words.firstIndex(where: { word in
            word.unicodeScalars.last.map(punctuation.contains) == true
        }) else { return preview }
        let firstSentence = words[...stop].joined(separator: " ").trimmingCharacters(in: punctuation)
        let headline = subject.trimmingCharacters(in: punctuation)
        if firstSentence != headline {
            guard let name = sender.split(separator: " ").first,
                  let extra = firstSentence.range(of: " \(name) "),
                  firstSentence.replacingCharacters(in: extra, with: " ") == headline
            else { return preview }
        }
        let rest = words.dropFirst(stop + 1)
        return rest.isEmpty ? nil : rest.joined(separator: " ")
    }

    init(row: MxrMessageRow, lensKind: String, showSnippet: Bool, readOverride: Bool?, starOverride: Bool?) {
        let inbox = lensKind == "inbox"
        let primary: String
        if lensKind == "sent" {
            let names = row.to.map(\.displayName)
            primary = names.isEmpty ? "No recipients" : "To " + names.prefix(3).joined(separator: ", ")
        } else if !inbox, let participants = row.participants, participants.count > 1 {
            primary = participants.prefix(3).map { $0.displayName.split(separator: " ").first.map(String.init) ?? $0.displayName }.joined(separator: ", ")
        } else {
            primary = row.sender.isEmpty ? (row.sender_detail ?? "Unknown sender") : row.sender
        }
        let subject = row.subject.isEmpty ? "No subject" : row.subject
        let snippet = row.snippet.trimmingCharacters(in: .whitespacesAndNewlines)
        let secondary = !inbox && showSnippet && !snippet.isEmpty ? "\(subject) · \(snippet)" : subject
        let count = row.message_count.map(Int.init)
        self.init(
            id: row.thread_id,
            threadID: row.thread_id,
            accountID: row.account_id,
            primary: primary,
            secondary: secondary,
            preview: inbox && showSnippet ? Self.inboxPreview(snippet, subject: subject, sender: primary) : nil,
            date: row.date,
            unread: readOverride.map { !$0 } ?? row.unread,
            starred: starOverride ?? row.starred,
            hasAttachments: row.has_attachments,
            count: count,
            messageIDs: row.allMessageIDs,
            latestMessageID: row.id,
            starredMessageIDs: row.starred_message_ids ?? [],
            avatarName: row.sender.isEmpty ? (row.sender_detail ?? "?") : row.sender
        )
    }
}
