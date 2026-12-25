// implements: settings-screen
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI
import XCTest

/// Settings › Programs as the daemon serves it to the iPhone.
@MainActor
final class ProgramsSnapshotTests: XCTestCase {
    func test_programs() throws {
        var state = ServerSettingsFeature.State(key: .programs)
        state.document = try SampleViews.document("programs-ios")
        let store = Store(initialState: state) { ServerSettingsFeature() }
        assertScreen([.light], inWindow: true) { ScreenFrame(height: 900) { NavigationStack { ProgramsScreen(store: store) } } }
    }
}
