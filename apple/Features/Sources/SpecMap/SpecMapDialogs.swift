// implements: spec-map-apps
import AlondraContract
import ComposableArchitecture
import SwiftUI

public extension View {
    /// What the map asks over the screen that shows it, when it shows one. Only the screen in sight asks: `active`.
    func specMapDialogs(_ store: StoreOf<SpecMapFeature>?, active: Bool = true) -> some View {
        modifier(SpecMapDialogs(store: store, active: active))
    }
}

private struct SpecMapDialogs: ViewModifier {
    let store: StoreOf<SpecMapFeature>?
    let active: Bool

    func body(content: Content) -> some View {
        content
            .modifier(ChangeRequestDialogs(store: store, active: active && store?.listShown != true))
            .sheet(isPresented: Binding(get: { active && store?.listShown == true }, set: { if !$0, store?.listShown == true { store?.send(.listClosed) } })) {
                if let store {
                    ChangeRequestsList(store: store)
                        .modifier(ChangeRequestDialogs(store: store, active: store.listShown))
                        .specSheetFrame(height: 480)
                }
            }
            .confirmationDialog(
                store?.choosing?.label ?? "", isPresented: Binding(get: { active && store?.choosing != nil }, set: { if !$0, store?.choosing != nil { store?.send(.menuClosed) } }),
                titleVisibility: .visible, presenting: store?.choosing
            ) { action in
                ForEach(action.options, id: \.id) { option in
                    Button(option.label) { store?.send(.optionPicked(action, optionID: option.id)) }
                }
            } message: { action in
                if let description = action.description { Text(description) }
            }
    }
}

/// What a change that waits to be sent asks, over the map or over the list of them.
private struct ChangeRequestDialogs: ViewModifier {
    let store: StoreOf<SpecMapFeature>?
    let active: Bool

    func body(content: Content) -> some View {
        content
            .sheet(item: Binding(get: { active ? store?.draft : nil }, set: { if $0 == nil, store?.draft != nil { store?.send(.draftCancelled) } })) { draft in
                if let store { ChangeDraftSheet(store: store, draft: draft).specSheetFrame(height: 300) }
            }
            .alert(
                store?.question?.title ?? "", isPresented: Binding(get: { active && store?.question != nil }, set: { if !$0, store?.question != nil { store?.send(.sendCancelled) } }),
                presenting: store?.question
            ) { question in
                Button(question.button) { store?.send(.sendConfirmed) }
                Button("Cancel", role: .cancel) { store?.send(.sendCancelled) }
            } message: { question in
                Text(question.message)
            }
            .alert(
                store?.failure ?? "", isPresented: Binding(get: { active && store?.failure != nil }, set: { if !$0, store?.failure != nil { store?.send(.failureDismissed) } })
            ) {
                Button("OK", role: .cancel) { store?.send(.failureDismissed) }
            }
    }
}

private extension View {
    @ViewBuilder func specSheetFrame(height: CGFloat) -> some View {
        #if os(macOS)
        frame(minWidth: 460, minHeight: height)
        #else
        presentationDetents([.medium, .large])
        #endif
    }
}
