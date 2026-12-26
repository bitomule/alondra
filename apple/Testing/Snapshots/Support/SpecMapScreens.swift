// implements: spec-map-apps
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI

/// The screens of the iPhone that show a task's specs, over what `mac` serves.
@MainActor
enum SpecMapScreens {
    static let files = StoredFiles { _ in SpecSheetFixtures.mockupPNG }

    /// The card, with its map read behind it unless the Mac hides it.
    static func card(_ mac: SpecMapMac) throws -> StoreOf<CardDetailFeature> {
        let document = try unwrapped(mac.card())
        var state = CardDetailFeature.State(key: ViewKey(rawValue: document.key))
        state.screen.document = document
        state.screen.phase = .loaded
        let store = Store(initialState: state) { CardDetailFeature() } withDependencies: { world(mac, &$0) }
        store.send(.screen(.loaded(document)))
        if !mac.isMapHidden, store.specs != nil { store.send(.specs(.loaded(try mac.map()))) }
        return store
    }

    /// A card without a map, once the app has read it.
    static func plain(_ document: ViewDocument) -> StoreOf<CardDetailFeature> {
        let store = ScreenStores.cardDetail(document)
        store.send(.screen(.loaded(document)))
        return store
    }

    static func specs(_ mac: SpecMapMac) throws -> StoreOf<SpecMapFeature> {
        try withDependencies { world(mac, &$0) } operation: {
            let state = try unwrapped(SpecMapFeature.State(document: mac.map(), client: .ios))
            return Store(initialState: state) { SpecMapFeature() } withDependencies: { world(mac, &$0) }
        }
    }

    /// The first screen of the map.
    static func summary(_ mac: SpecMapMac) throws -> some View {
        SpecMapScreen(store: try specs(mac)) { _ in }.environment(\.storedFiles, files)
    }

    static func node(_ id: String, _ mac: SpecMapMac, files: StoredFiles = SpecMapScreens.files) throws -> some View {
        let specs = try specs(mac)
        let store = Store(initialState: SpecNodeFeature.State(node: id, specs: specs.state)) { SpecNodeFeature() }
        return SpecNodeView(store: store) { _ in }.environment(\.storedFiles, files)
    }

    private static func world(_ mac: SpecMapMac, _ dependencies: inout DependencyValues) {
        mac.serve(&dependencies)
        dependencies.defaultInMemoryStorage = InMemoryStorage()
        dependencies.continuousClock = TestClock()
        dependencies.uuid = UUIDGenerator { UUID() }
    }

    private struct NoMap: Error {}
    private static func unwrapped<Value>(_ value: Value?) throws -> Value {
        guard let value else { throw NoMap() }
        return value
    }
}
