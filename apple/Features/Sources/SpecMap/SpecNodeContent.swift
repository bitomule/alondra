// implements: spec-map-apps
import AlondraContract
import AlondraDesign
import ComposableArchitecture
import SwiftUI

/// A node of the map read in full: its header, the blocks the daemon sent, the changes the reader
/// asked for on it, the nodes under it that no block leads to and the diff of its file.
public struct SpecNodeContent: View {
    let store: StoreOf<SpecMapFeature>
    let node: MapNode
    let path: [String]
    let follow: (AlondraContract.Link) -> Void

    public init(store: StoreOf<SpecMapFeature>, node: MapNode, path: [String] = [], follow: @escaping (AlondraContract.Link) -> Void) {
        self.store = store; self.node = node; self.path = path; self.follow = follow
    }

    public var body: some View {
        let content = store.map.content(of: node)
        VStack(alignment: .leading, spacing: 20) {
            if node.kind == .summary { SpecMapStanding(map: store.map) } else { MapNodeHeader(node: node, path: path) }
            ForEach(content.blocks.indices, id: \.self) { index in
                if content.blocks[index] == .unsupported {
                    UnsupportedItemView()
                } else {
                    MapBlockView(block: content.blocks[index], requested: store.requested, open: open, follow: follow)
                }
            }
            ForEach(store.state.requests(on: node.id)) { ChangeRequestCard(store: store, request: $0) }
            ForEach(content.groups) { group in
                VStack(alignment: .leading, spacing: 8) {
                    if let title = group.title { MapHeading(title) }
                    MapRowsCard(group.nodes) { child in
                        MapRowButton(MapRowView(node: child, hasRequest: store.requested.contains(child.id))) { open(child.id) }
                    }
                }
            }
            if let diff = node.diff { MapDiffView(diff: diff) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func open(_ node: String) { store.send(.nodeOpened(node)) }
}
