// implements: spec-map-apps
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// The nodes of the map as a tree: up and down move through it, left and right close and open.
struct MacSpecTree: View {
    let store: StoreOf<SpecMapFeature>
    @FocusState private var focused: Bool

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    ForEach(store.position.rows(in: store.map)) { row in
                        MacSpecTreeRow(row: row, selected: row.id == store.position.selected, hasRequest: store.requested.contains(row.id)) {
                            focused = true
                            store.send(.nodeOpened(row.id))
                        } toggle: { store.send(.nodeToggled(row.id)) }
                    }
                }
                .padding(10)
            }
            .focusable()
            .focused($focused)
            .focusEffectDisabled()
            .onKeyPress(keys: [.upArrow, .downArrow, .leftArrow, .rightArrow]) { press in
                guard let move = Self.move(press.key) else { return .ignored }
                store.send(.moved(move))
                return .handled
            }
            .onAppear { proxy.scrollTo(store.position.selected) }
            .onChange(of: store.position.selected) { _, selected in proxy.scrollTo(selected) }
        }
        .onAppear { focused = true }
        .accessibilityIdentifier("specs.tree")
    }

    static func move(_ key: KeyEquivalent) -> SpecMapPosition.Move? {
        switch key {
        case .upArrow: .up
        case .downArrow: .down
        case .leftArrow: .left
        case .rightArrow: .right
        default: nil
        }
    }
}
