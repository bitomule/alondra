// implements: spec-map-apps
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// The map of a task's specs on the Mac: the tree of its nodes beside the one that is selected.
struct MacSpecMapView: View {
    let store: StoreOf<SpecMapFeature>
    /// A reply is being written: the keys of the node are its letters.
    var typing = false
    let follow: (AlondraContract.Link) -> Void

    var body: some View {
        HStack(spacing: 0) {
            MacSpecTree(store: store).frame(width: 290)
            Divider()
            if let node = store.map.node(store.position.selected) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 18) {
                        MacSpecNodeActions(store: store, node: node, typing: typing)
                        SpecNodeContent(store: store, node: node, path: store.map.path(to: node.id), follow: follow)
                    }
                    .frame(maxWidth: 760, alignment: .leading).padding(24)
                }
                .id(node.id)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .accessibilityIdentifier("specs.node")
            }
        }
    }
}
