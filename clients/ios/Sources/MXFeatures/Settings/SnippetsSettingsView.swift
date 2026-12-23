import SwiftUI

struct SnippetsSettingsView: View {
    enum Editing: Identifiable {
        case new
        case existing(MxrSnippet)

        var id: String {
            switch self {
            case .new: "new"
            case .existing(let snippet): snippet.name
            }
        }
    }

    @Environment(AppStore.self) private var store
    @Environment(\.mxTheme) private var theme
    @State private var load: SettingsLoad<[MxrSnippet]> = .loading
    @State private var editing: Editing?
    @State private var pendingDelete: MxrSnippet?

    var body: some View {
        SettingsScaffold("Snippets") {
            switch load {
            case .loading:
                SettingsLoadingView()
            case .failed(let problem):
                SettingsProblemView(problem: problem) { Task { await reload() } }
            case .loaded(let snippets):
                if snippets.isEmpty {
                    MXEmptyState(
                        title: "No snippets yet.",
                        next: "Save text you type often. In compose, type ;name to insert it.",
                        action: store.isSampleMode ? nil : MXEmptyStateAction("Add snippet", glyph: .add) { editing = .new }
                    )
                } else {
                    list(snippets)
                }
            }
        }
        .refreshable { await reload() }
        .task { await reload() }
        .sheet(item: $editing) { item in
            editor(item)
        }
        .confirmationDialog(
            "Delete ;\(pendingDelete?.name ?? "")?",
            isPresented: Binding(get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }),
            titleVisibility: .visible,
            presenting: pendingDelete
        ) { snippet in
            Button("Delete snippet", role: .destructive) {
                Task { await delete(snippet) }
            }
            .accessibilityIdentifier("settings.snippets.delete.confirm")
        } message: { _ in
            Text("Messages you already sent keep their text.")
        }
    }

    @ViewBuilder
    private func list(_ snippets: [MxrSnippet]) -> some View {
        HomeSectionTitle("\(snippets.count) snippet\(snippets.count == 1 ? "" : "s")")
        HomeCard {
            ForEach(Array(snippets.enumerated()), id: \.element.id) { index, snippet in
                SettingsRow(title: ";\(snippet.name)", detail: preview(snippet), showsDivider: index < snippets.count - 1) {
                    Menu {
                        Button("Edit") { editing = .existing(snippet) }
                        Button("Delete", role: .destructive) { pendingDelete = snippet }
                    } label: {
                        MXIcon(.more, size: .row)
                            .foregroundStyle(theme.text2)
                            .frame(minWidth: MXHit.min, minHeight: MXHit.min)
                    }
                    .accessibilityLabel("Actions for \(snippet.name)")
                    .accessibilityIdentifier("settings.snippets.menu.\(snippet.name)")
                }
                .contentShape(Rectangle())
                .onTapGesture { editing = .existing(snippet) }
                .accessibilityIdentifier("settings.snippets.row.\(snippet.name)")
            }
        }
        SettingsNote("In compose, type ;name to insert a snippet.")
        MXSecondaryButton("Add snippet", glyph: .add, fullWidth: true) { editing = .new }
            .padding(.horizontal, MXSpace.pageX)
            .padding(.top, MXSpace.m)
            .accessibilityIdentifier("settings.snippets.add")
    }

    private func preview(_ snippet: MxrSnippet) -> String {
        let line = snippet.body.split(whereSeparator: \.isNewline).map(String.init).joined(separator: " ")
        let text = line.count > 80 ? String(line.prefix(80)) + "..." : line
        guard !snippet.vars.isEmpty else { return text }
        return "\(text)\nFills in: \(snippet.vars.joined(separator: ", "))"
    }

    private func editor(_ item: Editing) -> some View {
        let existingNames = Set(load.value?.map(\.name) ?? [])
        let initial: SettingsTextEditorSheet.Draft
        let isNew: Bool
        let vars: [String]
        switch item {
        case .new:
            initial = .init(name: "", body: "")
            isNew = true
            vars = []
        case .existing(let snippet):
            initial = .init(name: snippet.name, body: snippet.body)
            isNew = false
            vars = snippet.vars
        }
        return SettingsTextEditorSheet(
            title: isNew ? "New snippet" : "Edit snippet",
            nameLabel: "Name",
            namePlaceholder: "thanks",
            bodyLabel: "Text",
            bodyPlaceholder: "Thanks, I will get back to you soon.",
            note: "Type ;name in compose to insert it.",
            initial: initial,
            isRenamable: isNew,
            identifier: "settings.snippets.editor",
            validate: { draft in
                let name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
                if name.isEmpty { return "Give the snippet a name." }
                if name.contains("/") || name.contains(" ") || name.hasPrefix(";") { return "Use one word, without spaces, / or ;." }
                if isNew && existingNames.contains(name) { return "A snippet with this name exists. Edit it instead." }
                if draft.body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "Write the snippet text." }
                return nil
            },
            save: { draft, onPermission in
                let name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
                let saved = await store.settingsChange(doing: "save the snippet", success: "Snippet saved", onPermission: onPermission) {
                    try await store.api.saveSnippet(name: name, body: draft.body, vars: vars)
                }
                if saved { await reload() }
                return saved
            }
        )
    }

    private func reload() async {
        if store.isSampleMode {
            load = .loaded(SampleSettingsProvider.snippets())
            return
        }
        if load.value == nil { load = .loading }
        do {
            load = .loaded(try await store.api.fetchSnippets())
        } catch {
            load = .failed(SettingsProblem(error, doing: "load snippets"))
        }
    }

    private func delete(_ snippet: MxrSnippet) async {
        pendingDelete = nil
        let saved = await store.settingsChange(doing: "delete the snippet", success: "Snippet deleted") {
            try await store.api.deleteSnippet(name: snippet.name)
        }
        if saved { await reload() }
    }
}
