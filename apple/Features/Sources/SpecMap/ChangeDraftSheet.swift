// implements: spec-map-apps
import AlondraDesign
import ComposableArchitecture
import SwiftUI

/// Where a change is written: what it is about, the words, and why the daemon refused them before.
public struct ChangeDraftSheet: View {
    let store: StoreOf<SpecMapFeature>
    let draft: SpecMapFeature.Draft
    @FocusState private var focused: Bool

    public init(store: StoreOf<SpecMapFeature>, draft: SpecMapFeature.Draft) { self.store = store; self.draft = draft }

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    HStack(alignment: .top, spacing: 12) {
                        Capsule().fill(Palette.dawn).frame(width: 3)
                        Text(draft.about).font(.callout).foregroundStyle(.secondary).lineLimit(6)
                    }
                    .fixedSize(horizontal: false, vertical: true)
                    if let refusal = store.draft?.refusal {
                        Label(refusal, systemImage: "exclamationmark.triangle.fill").font(.callout).foregroundStyle(Palette.rose)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    TextField(placeholder, text: Binding(get: { store.draft?.text ?? "" }, set: { store.send(.draftChanged($0)) }), axis: .vertical)
                        .textFieldStyle(.plain).font(.body).lineLimit(4...12).focused($focused)
                }
                .padding(20).frame(maxWidth: .infinity, alignment: .leading)
            }
            .specSheetTitle(draft.request == nil ? Text("Request a change") : Text("Edit the request"))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { store.send(.draftCancelled) } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save", systemImage: "checkmark") { store.send(.draftSaved) }.disabled(store.draft?.canSave != true)
                }
            }
        }
        .onAppear { focused = true }
    }

    private var placeholder: String { store.map.action("ask")?.replyPlaceholder ?? "" }
}
