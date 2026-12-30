// implements: spec-map-apps
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// A node of the map as a screen: its content, what it allows in the toolbar's menu and the changes
/// that wait to be sent at the bottom.
public struct SpecNodeView: View {
    let store: StoreOf<SpecNodeFeature>
    let openView: (ViewKey) -> Void
    @Environment(\.openURL) private var openURL

    public init(store: StoreOf<SpecNodeFeature>, openView: @escaping (ViewKey) -> Void) { self.store = store; self.openView = openView }

    private var specs: StoreOf<SpecMapFeature> { store.scope(state: \.specs, action: \.specs) }

    public var body: some View {
        let node = store.specs.map.node(store.node)
        ScrollView {
            if let node { SpecNodeContent(store: specs, node: node, follow: follow).mutedWhileSaved().padding(20) }
        }
        .background(DawnBackground())
        .paneTitle(Text(verbatim: node?.title ?? ""))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar { SpecNodeMenu(store: specs, node: node) }
        .safeAreaBar(edge: .bottom) { ChangeRequestsBar(store: specs).padding(.horizontal, 16).padding(.bottom, 8) }
        .specMapDialogs(specs, active: store.isOnTop)
        .accessibilityIdentifier("specs.node")
    }

    private func follow(_ link: AlondraContract.Link) {
        switch link {
        case .view(let key): openView(ViewKey(rawValue: key))
        case .url(let url): if let destination = URL(string: url) { openURL(destination) }
        case .local: break
        }
    }
}
