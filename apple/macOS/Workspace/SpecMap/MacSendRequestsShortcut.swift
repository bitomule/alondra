// implements: spec-map-apps
import AlondraContract
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// The key the summary line names to send the changes, kept off screen on a card and on its map.
struct MacSendRequestsShortcut: View {
    let store: StoreOf<SpecMapFeature>
    let typing: Bool

    var body: some View {
        if let action = store.map.action("send"), action.enabled, !typing {
            Button(action.label) { store.send(.sendTapped) }
                .keyboardShortcut(action.key.flatMap(KeyboardShortcut.init(typed:)))
                .opacity(0).frame(width: 0, height: 0).accessibilityHidden(true)
        }
    }
}
