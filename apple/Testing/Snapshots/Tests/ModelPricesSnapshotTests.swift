// implements: settings-screen/models-and-prices
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI
import XCTest

/// Settings › Models and prices as the daemon serves it to the iPhone: the switch, the last check,
/// what changed and every model with its price and where the price comes from.
@MainActor
final class ModelPricesSnapshotTests: XCTestCase {
    private func settings(_ document: ViewDocument) -> some View {
        var state = ServerSettingsFeature.State(key: .modelPrices)
        state.document = document
        let store = Store(initialState: state) { ServerSettingsFeature() }
        return NavigationStack { ModelPricesScreen(store: store) }
    }

    func test_modelPrices() throws {
        let document = try SampleViews.document("model-prices-ios")
        assertScreen([.light, .dark], inWindow: true) { ScreenFrame(height: 1400) { settings(document) } }
    }

    func test_modelPrices_spanish() throws {
        let document = try SampleViews.document("model-prices-ios-es")
        assertScreen([.light, .dark], language: .spanish, inWindow: true) { ScreenFrame(height: 1400) { settings(document) } }
    }
}
