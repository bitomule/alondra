// implements: spec-map-apps
import AlondraContract
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// What the daemon allows on a node, in the menu of its screen; nothing when it allows nothing.
public struct SpecNodeMenu: ToolbarContent {
    let store: StoreOf<SpecMapFeature>
    let node: MapNode?

    public init(store: StoreOf<SpecMapFeature>, node: MapNode?) { self.store = store; self.node = node }

    public var body: some ToolbarContent {
        if let node, !node.actions.isEmpty {
            ToolbarItem(placement: .topBarTrailing) {
                Menu("More actions", systemImage: "ellipsis") {
                    ForEach(node.actions.indices, id: \.self) { index in
                        let action = node.actions[index]
                        Button(action.label) { store.send(.actionTapped(action, node: node.id)) }.disabled(!action.enabled)
                    }
                }
                .accessibilityIdentifier("specs.actions")
            }
        }
    }
}
