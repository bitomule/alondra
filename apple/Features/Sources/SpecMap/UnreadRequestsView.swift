// implements: spec-map-apps
import AlondraDesign
import ComposableArchitecture
import SwiftUI

/// The changes that wait to be sent on a card whose map is not read: the daemon's line and its
/// action, which asks first.
public struct UnreadRequestsView: View {
    let store: StoreOf<SpecMapFeature>
    public init(store: StoreOf<SpecMapFeature>) { self.store = store }

    public var body: some View {
        if !store.isRead, let line = store.line, let send = store.map.action("send") {
            VStack(alignment: .leading, spacing: 10) {
                Text(line).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
                Button(send.label) { store.send(.sendTapped) }.buttonStyle(.bordered).tint(Palette.dawn).disabled(!send.enabled || !store.requests.isSettled)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("specs.unread")
        }
    }
}
