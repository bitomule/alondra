// implements: spec-map-apps
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// The specs of a task on a screen of their own: the summary of its map, which leads to every node.
public struct SpecMapScreen: View {
    let store: StoreOf<SpecMapFeature>
    let follow: (AlondraContract.Link) -> Void

    public init(store: StoreOf<SpecMapFeature>, follow: @escaping (AlondraContract.Link) -> Void) { self.store = store; self.follow = follow }

    public var body: some View {
        let summary = store.map.summaryNode
        ScrollView {
            if let summary { SpecNodeContent(store: store, node: summary, follow: follow).padding(20) }
        }
        .background(DawnBackground())
        .paneTitle(Text(verbatim: summary?.title ?? ""))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { SpecNodeMenu(store: store, node: summary) }
        .safeAreaBar(edge: .bottom) { ChangeRequestsBar(store: store).padding(.horizontal, 16).padding(.bottom, 8) }
        .specMapDialogs(store, active: !store.isCovered)
        .accessibilityIdentifier("specs.summary")
    }
}
