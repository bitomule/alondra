// implements: spec-map-apps
import ComposableArchitecture
import SwiftUI

/// Chooses between the card's own text and its specs, in the daemon's words.
public struct SpecTabPicker: View {
    let store: StoreOf<SpecMapFeature>
    public init(store: StoreOf<SpecMapFeature>) { self.store = store }

    public var body: some View {
        if !store.tabs.isEmpty {
            Picker("What to read", selection: Binding(get: { store.tab ?? "" }, set: { store.send(.tabSelected($0)) })) {
                ForEach(store.tabs, id: \.id) { Text($0.title).tag($0.id) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .accessibilityIdentifier("specs.tabs")
        }
    }
}
