import SwiftUI

struct InboxConversationRow: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @Environment(\.mxDensity) private var density
    @Environment(\.dynamicTypeSize) private var typeSize

    let model: MailThreadRowModel
    let isLit: Bool
    let isEditing: Bool
    let isSelected: Bool
    let onOpen: () -> Void
    let onStar: (() -> Void)?
    let onSelect: (() -> Void)?

    private var verticalInset: CGFloat { density == .compact ? MXSpace.s : MXSpace.m }
    private var stacked: Bool { typeSize >= .xxxLarge }
    private var showsStar: Bool { !isEditing && (onStar != nil || model.starred) }
    private var account: MxrAccountSummary? {
        store.isMixingAccounts ? store.account(for: model.accountID) : nil
    }

    var body: some View {
        Button(action: onOpen) {
            VStack(alignment: .leading, spacing: MXSpace.xxs) {
                if stacked {
                    metadata
                    sender
                } else {
                    HStack(spacing: MXSpace.s) {
                        sender
                        Spacer(minLength: 0)
                        metadata.fixedSize()
                    }
                }
                VStack(alignment: .leading, spacing: MXSpace.xxs) {
                    Text(model.secondary ?? "No subject")
                        .mxFont(.control, weight: model.unread ? 600 : 400)
                        .foregroundStyle(theme.text1.opacity(model.unread ? 1 : 0.86))
                        .lineLimit(stacked ? 3 : 1)
                    if let preview = model.preview {
                        Text(preview)
                            .mxFont(.control)
                            .foregroundStyle(theme.text2)
                            .lineLimit(stacked || density == .comfortable ? 2 : 1)
                    }
                }
                .padding(.trailing, showsStar ? MXHit.min - MXSpace.rowX : 0)
            }
            .multilineTextAlignment(.leading)
            .padding(.leading, MXSpace.rowX + MXSpace.leadW + MXSpace.leadGap)
            .padding(.trailing, MXSpace.rowX)
            .padding(.vertical, verticalInset)
            .frame(maxWidth: .infinity, minHeight: density.twoLineHeight, alignment: .leading)
            .contentShape(Rectangle())
            .modifier(MXRowAccessibility(label: spokenSummary, isSelected: isSelected))
        }
        .buttonStyle(.mxRow)
        .accessibilityIdentifier("inbox.thread.\(model.id)")
        .overlay(alignment: .topLeading) {
            leadingControl
                .padding(.leading, MXSpace.rowX - (MXHit.min - MXSpace.leadW) / 2)
                .padding(.top, verticalInset)
        }
        .overlay(alignment: .bottomTrailing) {
            if showsStar {
                if let onStar {
                    Button {
                        MXHaptics.shared.rowSelected()
                        onStar()
                    } label: {
                        star
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(model.starred ? "Remove star" : "Star")
                    .accessibilityHint(model.primary)
                    .accessibilityIdentifier("inbox.star.\(model.id)")
                } else {
                    star.accessibilityHidden(true)
                }
            }
        }
        .background(isSelected ? theme.selection : isLit ? theme.inkLamp : Color.clear)
    }

    @ViewBuilder private var leadingControl: some View {
        if !isEditing, let onSelect {
            Button(action: onSelect) {
                leadingMark
                    .frame(width: MXHit.min, height: MXHit.min)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Select \(model.primary)")
            .accessibilityIdentifier("inbox.select.\(model.id)")
        } else {
            leadingMark
                .frame(width: MXHit.min, height: MXHit.min)
                .accessibilityHidden(true)
                .allowsHitTesting(false)
        }
    }

    @ViewBuilder private var leadingMark: some View {
        if isEditing {
            MXIcon(isSelected ? .checkboxChecked : .checkbox, size: .toolbar)
                .foregroundStyle(isSelected ? theme.signal : theme.text3)
                .frame(width: MXSpace.leadW, height: MXSpace.leadW)
        } else {
            MXAvatar(name: model.avatarName, size: MXSpace.leadW)
                .overlay(alignment: .bottomTrailing) {
                    if let account {
                        Text(account.shortTag.prefix(3))
                            .font(.caption2.weight(.bold))
                            .dynamicTypeSize(...DynamicTypeSize.large)
                            .foregroundStyle(theme.accountColors(for: store.accountSlot(for: account.id)).fill)
                            .padding(.horizontal, 3)
                            .frame(minWidth: 16, minHeight: 16)
                            .background(theme.inkLamp, in: Capsule())
                            .overlay(Capsule().stroke(theme.inkDesk, lineWidth: 1.5))
                            .offset(x: 4, y: 4)
                    }
                }
        }
    }

    private var sender: some View {
        HStack(alignment: .firstTextBaseline, spacing: MXSpace.xs + MXSpace.xxs) {
            Text(model.primary)
                .mxFont(.body, weight: model.unread ? 650 : 500)
                .foregroundStyle(theme.text1)
                .lineLimit(stacked ? 2 : 1)
            if let count = model.count, count > 1 {
                Text(count.formatted())
                    .mxFont(.meta)
                    .foregroundStyle(theme.text2)
                    .fixedSize()
            }
        }
    }

    private var metadata: some View {
        HStack(spacing: MXSpace.s) {
            if model.hasAttachments {
                MXIcon(.attachment, size: .meta)
                    .foregroundStyle(theme.text2)
            }
            Text(MXDate.inbox(model.date))
                .mxFont(.meta, weight: model.unread ? 600 : 400)
                .foregroundStyle(model.unread ? theme.text1 : theme.text2)
                .monospacedDigit()
            Circle()
                .fill(theme.id == .paper ? theme.text1 : theme.signal)
                .frame(width: MXSize.liveDot, height: MXSize.liveDot)
                .opacity(model.unread ? 1 : 0)
        }
    }

    private var star: some View {
        MXIcon(model.starred ? .starred : .star, size: .toolbar)
            .foregroundStyle(model.starred ? theme.star : theme.text3)
            .frame(width: MXHit.min, height: MXHit.min)
            .contentShape(Rectangle())
    }

    private var spokenSummary: String {
        var parts = [model.accessibilityText]
        if let count = model.count, count > 1 {
            parts.append(MailText.plural(count, "message"))
        }
        if let account { parts.append(account.name) }
        return MailThreadRowModel.sentences(parts)
    }
}
