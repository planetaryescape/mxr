import SwiftUI

struct MessagesPersonRow: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    let row: MxrMessagesRow
    let screen: ModeScreenState
    let onNavigate: (AppRoute) -> Void

    private func secondaryLine(_ row: MxrMessagesRow) -> String? {
        if let draft = row.draft {
            return draft.text
        }
        if let preview = row.preview, !preview.text.isEmpty {
            return "\u{201C}\(preview.text)\u{201D}"
        }
        return row.topics.first?.subject
    }

    var body: some View {
        let actions = ModeActions(store: store)
        let edges = rowEdges(row, actions: actions)
        let time = MXDate.compact(row.last_at)
        let groupCount = row.kind == "group" ? Int(row.topics.first?.message_count ?? 0) : nil
        return MXSwipeRow(id: row.id, leading: edges.leading, trailing: edges.trailing) {
            Button {
                store.litRowID = row.id
                onNavigate(.person(
                    personKey: row.person?.id ?? row.id,
                    accountID: row.account_id,
                    initialTopicID: row.primaryThreadID
                ))
            } label: {
                MXRow(
                    primary: row.title,
                    secondary: secondaryLine(row),
                    isUnread: row.unread,
                    isLit: store.litRowID == row.id,
                    count: groupCount,
                    hasDraft: row.draft != nil,
                    accessibilityLabel: ModeText.joined([
                        row.title,
                        row.unread ? "Unread" : nil,
                        row.draft != nil ? "Draft" : nil,
                        secondaryLine(row),
                        time,
                        row.your_turn ? "Your turn" : nil,
                        row.pace_label
                    ])
                ) {
                    MXAvatar(name: row.title)
                } trail: {
                    if row.pinned {
                        MXIcon(.pinned, size: .meta)
                            .foregroundStyle(theme.text3)
                    }
                    if store.isMixingAccounts {
                        MXAccountMark(tag: store.accountTag(for: row.account_id), slot: store.accountSlot(for: row.account_id))
                    }
                    MXRowTime(time, tone: row.overdue ? .cue : .faint)
                }
            }
            .buttonStyle(.mxRow)
        }
        .contextMenu {
            MXSwipeActionButtons(leading: edges.leading, trailing: edges.trailing)
            if let messageID = row.preview?.message_id ?? row.topics.first?.reply_to_message_id {
                Button {
                    screen.moveTarget = ModeMoveTarget(
                        messageID: messageID,
                        senderLabel: row.title,
                        subjectLabel: row.topics.first?.subject ?? row.title,
                        senderRule: false
                    )
                } label: {
                    Label("Move email…", systemImage: MXGlyph.move.systemName)
                }
            }
        }
    }

    private func rowEdges(_ row: MxrMessagesRow, actions: ModeActions) -> (leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        guard actions.canTriage else { return (nil, nil) }
        let store = self.store
        let screen = self.screen
        let messageIDs = row.topics.flatMap(\.message_ids)
        let label = row.topics.first?.subject ?? row.title
        var read: MXSwipeAction?
        if !messageIDs.isEmpty {
            read = MXSwipeAction(
                id: "read",
                title: row.unread ? "Mark read" : "Mark unread",
                glyph: row.unread ? .read : .unread,
                tone: .neutral,
                removesRow: false
            ) {
                Task { await store.toggleRead(messageIDs: messageIDs, read: row.unread) }
            }
        }
        var pin: MXSwipeAction?
        if let email = row.person?.addresses.first, !email.isEmpty {
            let accountID = row.account_id
            let pinned = row.pinned
            let name = row.person?.name ?? row.title
            pin = MXSwipeAction(
                id: "pin",
                title: pinned ? "Unpin" : "Pin",
                glyph: pinned ? .pinned : .pin,
                tone: .cue,
                removesRow: false
            ) {
                Task { await store.togglePersonPinned(accountID: accountID, email: email, pinned: !pinned, name: name) }
            }
        }
        var leading: MXSwipeEdge?
        if let read {
            leading = MXSwipeEdge(short: read, long: pin)
        } else if let pin {
            leading = MXSwipeEdge(short: pin)
        }
        guard let threadID = row.primaryThreadID else { return (leading, nil) }
        let done = MXSwipeAction(id: "done", title: "Done here", glyph: .doneHere, tone: .signal) {
            Task { await store.markModeDone(mode: "messages", threadID: threadID, label: label) }
        }
        var later: MXSwipeAction?
        if let replyTo = row.topics.first?.reply_to_message_id, !replyTo.isEmpty {
            let rowID = row.id
            later = MXSwipeAction(id: "reply-later", title: "Reply later", glyph: .replyLater, tone: .cue) {
                screen.hide(rowID)
                Task {
                    let ok = await actions.replyLater(messageID: replyTo, label: label)
                    if !ok { screen.unhide(rowID) }
                }
            }
        }
        return (leading, MXSwipeEdge(short: done, long: later))
    }

}
