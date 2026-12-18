import SwiftUI
import UIKit

public enum MXGlyph: String, CaseIterable, Sendable {
    case messages
    case todo
    case updates
    case reading
    case archive
    case inbox
    case arrivals
    case compose
    case draftForMe
    case edit
    case summarize
    case doneHere
    case snooze
    case letGo
    case trackersBlocked
    case star
    case starred
    case pin
    case pinned
    case attachment
    case reply
    case replyAll
    case forward
    case move
    case trash
    case unread
    case read
    case search
    case settings
    case accounts
    case drafts
    case sent
    case allMail
    case replyLater
    case label
    case copy
    case check
    case warning
    case offline
    case block
    case unsubscribe
    case more
    case chevronRight
    case chevronDown
    case up
    case down
    case close
    case expand
    case send
    case calendar
    case code
    case checkbox
    case checkboxChecked
    case undo
    case retry
    case share
    case textSize
    case tune
    case seen
    case folder
    case print
    case source
    case boxes
    case screener
    case add
    case sound
    case voice
    case devices
    case key
    case owed
    case deliveries
    case promises
    case focus
    case activity
    case analytics
    case openExternal
    case pause
    case resume
    case ask
    case category
    case sender
    case subscriptions
    case jobs
    case diagnostics
    case recovery
    case invite

    public var systemName: String {
        switch self {
        case .messages: "bubble.left.and.bubble.right"
        case .todo: "checklist"
        case .updates: "bell"
        case .reading: "newspaper"
        case .archive: "archivebox"
        case .inbox: "tray"
        case .arrivals: "arrow.down.to.line"
        case .compose: "square.and.pencil"
        case .draftForMe: "pencil.line"
        case .edit: "pencil"
        case .summarize: "text.quote"
        case .doneHere: "checkmark"
        case .snooze: "clock"
        case .letGo: "hand.wave"
        case .trackersBlocked: "shield"
        case .star: "star"
        case .starred: "star.fill"
        case .pin: "pin"
        case .pinned: "pin.fill"
        case .attachment: "paperclip"
        case .reply: "arrowshape.turn.up.left"
        case .replyAll: "arrowshape.turn.up.left.2"
        case .forward: "arrowshape.turn.up.right"
        case .move: "arrow.up.forward.square"
        case .trash: "trash"
        case .unread: "envelope.badge"
        case .read: "envelope.open"
        case .search: "magnifyingglass"
        case .settings: "gearshape"
        case .accounts: "person.2"
        case .drafts: "doc"
        case .sent: "paperplane"
        case .allMail: "tray.full"
        case .replyLater: "arrowshape.turn.up.backward.badge.clock"
        case .label: "tag"
        case .copy: "doc.on.doc"
        case .check: "checkmark"
        case .warning: "exclamationmark.triangle"
        case .offline: "wifi.slash"
        case .block: "nosign"
        case .unsubscribe: "minus.circle"
        case .more: "ellipsis"
        case .chevronRight: "chevron.right"
        case .chevronDown: "chevron.down"
        case .up: "chevron.up"
        case .down: "chevron.down"
        case .close: "xmark"
        case .expand: "arrow.up.left.and.arrow.down.right"
        case .send: "paperplane.fill"
        case .calendar: "calendar"
        case .code: "number"
        case .checkbox: "circle"
        case .checkboxChecked: "checkmark.circle.fill"
        case .undo: "arrow.uturn.backward"
        case .retry: "arrow.clockwise"
        case .share: "square.and.arrow.up"
        case .textSize: "textformat.size"
        case .tune: "slider.horizontal.3"
        case .seen: "eye"
        case .folder: "folder"
        case .print: "printer"
        case .source: "chevron.left.forwardslash.chevron.right"
        case .boxes: "square.grid.2x2"
        case .screener: "person.crop.circle.badge.questionmark"
        case .add: "plus"
        case .sound: "speaker.wave.2"
        case .voice: "waveform"
        case .devices: "laptopcomputer.and.iphone"
        case .key: "key"
        case .owed: "person.wave.2"
        case .deliveries: "shippingbox"
        case .promises: "hand.raised"
        case .focus: "scope"
        case .activity: "clock.arrow.circlepath"
        case .analytics: "chart.bar"
        case .openExternal: "arrow.up.right.square"
        case .pause: "pause.circle"
        case .resume: "play.circle"
        case .ask: "questionmark.bubble"
        case .category: "square.stack"
        case .sender: "building.2"
        case .subscriptions: "envelope.badge.person.crop"
        case .jobs: "gearshape.2"
        case .diagnostics: "stethoscope"
        case .recovery: "lifepreserver"
        case .invite: "calendar.badge.clock"
        }
    }

    public var label: String {
        switch self {
        case .messages: "Messages"
        case .todo: "To do"
        case .updates: "Updates"
        case .reading: "Reading"
        case .archive: "Archive"
        case .inbox: "Inbox"
        case .arrivals: "Arrivals"
        case .compose: "New message"
        case .draftForMe: "Draft for me"
        case .edit: "Edit"
        case .summarize: "Summarize"
        case .doneHere: "Done here"
        case .snooze: "Snooze"
        case .letGo: "Let go"
        case .trackersBlocked: "Trackers blocked"
        case .star: "Star"
        case .starred: "Starred"
        case .pin: "Pin"
        case .pinned: "Pinned"
        case .attachment: "Attachment"
        case .reply: "Reply"
        case .replyAll: "Reply all"
        case .forward: "Forward"
        case .move: "Move"
        case .trash: "Trash"
        case .unread: "Mark unread"
        case .read: "Mark read"
        case .search: "Search"
        case .settings: "Settings"
        case .accounts: "Accounts"
        case .drafts: "Drafts"
        case .sent: "Sent"
        case .allMail: "All mail"
        case .replyLater: "Reply later"
        case .label: "Label"
        case .copy: "Copy"
        case .check: "Done"
        case .warning: "Warning"
        case .offline: "Offline"
        case .block: "Block"
        case .unsubscribe: "Unsubscribe"
        case .more: "More"
        case .chevronRight: "Open"
        case .chevronDown: "Show more"
        case .up: "Previous"
        case .down: "Next"
        case .close: "Close"
        case .expand: "Expand"
        case .send: "Send"
        case .calendar: "Schedule"
        case .code: "Sign-in code"
        case .checkbox: "Not done"
        case .checkboxChecked: "Done"
        case .undo: "Undo"
        case .retry: "Retry"
        case .share: "Share"
        case .textSize: "Text size"
        case .tune: "Tune"
        case .seen: "Mark seen"
        case .folder: "Folder"
        case .print: "Print"
        case .source: "Original source"
        case .boxes: "Boxes"
        case .screener: "Screener"
        case .add: "Add"
        case .sound: "Sound"
        case .voice: "Voice"
        case .devices: "Devices"
        case .key: "Key"
        case .owed: "Owed"
        case .deliveries: "Deliveries"
        case .promises: "Promises"
        case .focus: "Focus"
        case .activity: "Activity"
        case .analytics: "Analytics"
        case .openExternal: "Open in Safari"
        case .pause: "Pause"
        case .resume: "Resume"
        case .ask: "Ask"
        case .category: "Category"
        case .sender: "Sender"
        case .subscriptions: "Subscriptions"
        case .jobs: "Jobs"
        case .diagnostics: "Diagnostics"
        case .recovery: "Recovery"
        case .invite: "Invite"
        }
    }

    public var image: Image { Image(systemName: systemName) }

    public var uiImage: UIImage? { UIImage(systemName: systemName) }
}

public enum MXIconSize: Sendable {
    case meta
    case row
    case toolbar
    case compose

    var pointSize: CGFloat {
        switch self {
        case .meta: 14
        case .row: 16
        case .toolbar: 20
        case .compose: 20
        }
    }

    var textStyle: UIFont.TextStyle {
        switch self {
        case .meta: .footnote
        case .row: .callout
        case .toolbar, .compose: .body
        }
    }

    var maximum: CGFloat {
        switch self {
        case .meta: 24
        case .row: 28
        case .toolbar: 30
        case .compose: 20
        }
    }
}

public struct MXIcon: View {
    let glyph: MXGlyph
    let size: MXIconSize

    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    public init(_ glyph: MXGlyph, size: MXIconSize = .row) {
        self.glyph = glyph
        self.size = size
    }

    public var body: some View {
        let pointSize = MXFontFactory.scaledSize(
            size.pointSize,
            textStyle: size.textStyle,
            maximum: size.maximum,
            dynamicTypeSize: dynamicTypeSize
        )
        glyph.image
            .font(.system(size: pointSize, weight: .regular))
            .accessibilityLabel(Text(glyph.label))
    }
}
