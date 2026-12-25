// implements: spec-map-apps
import AlondraDesign
import ComposableArchitecture
import SwiftUI

/// The specs under the card's own text: where they stand, the daemon's summary line and one row per
/// component and spec that changes. A row opens the map on its node.
public struct FoldedSpecsView: View {
    let store: StoreOf<SpecMapFeature>
    public init(store: StoreOf<SpecMapFeature>) { self.store = store }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let title = store.tabs.first(where: { $0.id == SpecMapFeature.specsTab })?.title { MapHeading(title) }
            SpecMapStanding(map: store.map)
            if !store.map.folded.isEmpty {
                MapRowsCard(store.map.folded) { node in
                    MapRowButton(MapRowView(node: node, hasRequest: store.requested.contains(node.id)), depth: node.kind == .component ? 0 : 1) {
                        store.send(.nodeOpened(node.id))
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("specs.folded")
    }
}
