// implements: spec-map-apps
import AlondraContract
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// What the daemon allows on the selected node, as buttons with the keys it gave them.
struct MacSpecNodeActions: View {
    let store: StoreOf<SpecMapFeature>
    let node: MapNode
    let typing: Bool

    var body: some View {
        if !node.actions.isEmpty {
            HStack(spacing: 8) {
                ForEach(node.actions.indices, id: \.self) { index in
                    let action = node.actions[index]
                    Button { store.send(.actionTapped(action, node: node.id)) } label: {
                        HStack(spacing: 8) {
                            Text(action.label)
                            if let key = action.key { MacKeyHint(key: key) }
                        }
                    }
                    .keyboardShortcut(typing ? nil : action.key.flatMap(KeyboardShortcut.init(typed:)))
                    .disabled(!action.enabled)
                }
            }
        }
    }
}

extension KeyboardShortcut {
    /// The key the daemon named by the character it types: «N» is Shift and n.
    init?(typed key: String) {
        guard key.count == 1, let character = key.lowercased().first else { return nil }
        self.init(KeyEquivalent(character), modifiers: key == key.lowercased() ? [] : .shift)
    }
}
