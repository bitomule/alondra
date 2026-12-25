// implements: settings-screen
import AlondraContract
import ComposableArchitecture
import SwiftUI

/// Settings' «Programs» row.
public struct ProgramsRow: View {
    let store: StoreOf<ServerSettingsFeature>

    public init(store: StoreOf<ServerSettingsFeature>) { self.store = store }

    public var body: some View {
        SettingsScreenRow(store: store, title: Text("Programs"), identifier: "settings.programs") {
            ProgramsScreen(store: store)
        }
    }
}

/// Settings › Programs: each installed program with its version and button, the automatic update and
/// the last check.
public struct ProgramsScreen: View {
    let store: StoreOf<ServerSettingsFeature>

    public init(store: StoreOf<ServerSettingsFeature>) { self.store = store }

    public var body: some View {
        SettingsScreenForm(store: store, title: Text("Programs"))
    }
}
