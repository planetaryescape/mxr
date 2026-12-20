import SwiftUI

struct InboxLayoutView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme

    var body: some View {
        @Bindable var settings = store
        List {
            Section {
                Toggle("Show mail modes", isOn: $settings.inboxLayout.showsModes)
                    .accessibilityIdentifier("layout.modes")
                if store.inboxLayout.showsModes {
                    Picker("Open Inbox", selection: $settings.inboxLayout.startsByDate) {
                        Text("By person").tag(false)
                        Text("By date").tag(true)
                    }
                    .pickerStyle(.segmented)
                    .accessibilityIdentifier("layout.start")
                }
            } header: {
                Text("When mxr opens")
            } footer: {
                Text(explanation)
                    .foregroundStyle(theme.text2)
            }
            .listRowBackground(theme.inkLamp)

            if store.inboxLayout.showsModes {
                Section {
                    ForEach(store.inboxLayout.order) { item in
                        HStack(spacing: MXSpace.m) {
                            MXIcon(item.glyph, size: .row)
                                .foregroundStyle(theme.signal)
                                .frame(width: 28)
                                .accessibilityHidden(true)
                            Text(item.title)
                        }
                        .accessibilityIdentifier("layout.\(item.id)")
                    }
                    .onMove { from, to in
                        store.inboxLayout.move(from: from, to: to)
                    }
                } header: {
                    HStack {
                        Text("Boxes")
                        Spacer()
                        if store.inboxLayout.order.first != .inbox {
                            Button("Put Inbox first") { store.inboxLayout.putInboxFirst() }
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(theme.signal)
                                .textCase(nil)
                                .frame(minHeight: MXHit.min)
                                .accessibilityIdentifier("layout.inboxFirst")
                        }
                    }
                } footer: {
                    Text("Drag to reorder. The first six become tiles. The last sits above your other mailboxes.")
                        .foregroundStyle(theme.text2)
                }
                .listRowBackground(theme.inkLamp)

                if store.inboxLayout.order != InboxShortcut.allCases {
                    Section {
                        Button("Reset order") { store.inboxLayout.resetOrder() }
                            .foregroundStyle(theme.signal)
                            .accessibilityIdentifier("layout.reset")
                    }
                    .listRowBackground(theme.inkLamp)
                }
            }
        }
        .environment(\.editMode, .constant(.active))
        .scrollContentBackground(.hidden)
        .background(theme.inkDesk.ignoresSafeArea())
        .foregroundStyle(theme.text1)
        .tint(theme.signal)
        .mxInlineTitle("Inbox and Boxes")
    }

    private var explanation: String {
        if !store.inboxLayout.showsModes {
            return "Inbox opens with the newest conversations first. Mail modes are hidden on this device. Your mail and other devices stay the same."
        }
        if store.inboxLayout.startsByDate {
            return "Open your newest conversations first. People, To do and the other modes stay in Boxes."
        }
        return "Inbox groups mail by person. Turn off mail modes to see your newest conversations first and hide the tiles."
    }
}
