// implements: settings-screen/models-and-prices
import AlondraContract
import ComposableArchitecture
import SwiftUI

/// Settings' «Models and prices» row.
public struct ModelPricesRow: View {
    let store: StoreOf<ServerSettingsFeature>

    public init(store: StoreOf<ServerSettingsFeature>) { self.store = store }

    public var body: some View {
        SettingsScreenRow(store: store, title: Text("Models and prices"), identifier: "settings.modelPrices") {
            ModelPricesScreen(store: store)
        }
    }
}

/// Settings › Models and prices: the automatic update, what changed lately and each model's price.
public struct ModelPricesScreen: View {
    let store: StoreOf<ServerSettingsFeature>

    public init(store: StoreOf<ServerSettingsFeature>) { self.store = store }

    public var body: some View {
        SettingsScreenForm(store: store, title: Text("Models and prices"))
    }
}
