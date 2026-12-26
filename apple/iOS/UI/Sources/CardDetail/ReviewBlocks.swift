// implements: card-reading
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

public struct CommentSheet: View {
    @Bindable var store: StoreOf<CardDetailFeature>
    let composing: CardDetailFeature.Composing

    @Environment(\.dismiss) private var dismiss
    @FocusState private var focused: Bool

    private var initial: String { store.comments[composing.anchor]?.text ?? "" }
    private var text: Binding<String> {
        Binding(get: { store.composing?.text ?? "" }, set: { store.send(.composingChanged($0)) })
    }

    public init(store: StoreOf<CardDetailFeature>, composing: CardDetailFeature.Composing) {
        self.store = store
        self.composing = composing
    }

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    HStack(alignment: .top, spacing: 12) {
                        Capsule().fill(Palette.dawn).frame(width: 3)
                        Text(ReviewFeedback.quote(composing.quote))
                            .font(.callout.italic())
                            .foregroundStyle(.secondary)
                            .lineLimit(6)
                    }
                    .fixedSize(horizontal: false, vertical: true)
                    TextField("What would you change here?", text: text, axis: .vertical)
                        .font(.body)
                        .lineLimit(4...12)
                        .focused($focused)
                }
                .padding(20)
            }
            .navigationTitle(initial.isEmpty ? String(localized: "Comment") : String(localized: "Edit Comment"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", systemImage: "xmark") { dismiss() }
                }
                if !initial.isEmpty {
                    ToolbarItem(placement: .destructiveAction) {
                        Button("Delete", systemImage: "trash", role: .destructive) { store.send(.commentDeleted) }
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save", systemImage: "checkmark") { store.send(.commentSaved) }
                        .disabled((store.composing?.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationBackground(.regularMaterial)
        .onAppear { focused = true }
    }
}
