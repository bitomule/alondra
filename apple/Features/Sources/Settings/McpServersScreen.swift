// implements: settings-screen/models-and-prices
import AlondraContract
import AlondraDesign
import ComposableArchitecture
import SwiftUI

/// Settings' «MCP servers» row.
public struct McpServersRow: View {
    let store: StoreOf<ServerSettingsFeature>

    public init(store: StoreOf<ServerSettingsFeature>) { self.store = store }

    public var body: some View {
        SettingsScreenRow(store: store, title: Text("MCP servers"), identifier: "settings.mcpServers") {
            McpServersScreen(store: store)
        }
    }
}

/// Settings › MCP servers: the daemon's list of servers, each with what it offers, on a screen of its own.
public struct McpServersScreen: View {
    let store: StoreOf<ServerSettingsFeature>

    public init(store: StoreOf<ServerSettingsFeature>) { self.store = store }

    public var body: some View {
        SettingsScreenForm(store: store, title: Text("MCP servers"))
    }
}

/// A row of Settings that opens a screen the daemon draws, with the daemon's one-line summary of it.
/// A daemon that sends no summary leaves the title alone.
struct SettingsScreenRow<Destination: View>: View {
    let store: StoreOf<ServerSettingsFeature>
    let title: Text
    let identifier: String
    @ViewBuilder let destination: () -> Destination

    var body: some View {
        Section {
            NavigationLink {
                destination()
            } label: {
                VStack(alignment: .leading, spacing: 2) {
                    title.foregroundStyle(Palette.ink)
                    if let summary = store.document?.summary {
                        Text(verbatim: summary).font(.footnote).foregroundStyle(.secondary)
                    }
                }
            }
            .accessibilityIdentifier(identifier)
        }
    }
}

struct SettingsScreenForm: View {
    let store: StoreOf<ServerSettingsFeature>
    let title: Text

    var body: some View {
        Form { ServerSettingsSection(store: store, showsTitle: false) }
            .serverSettingsPresentations(store)
            .formStyle(.grouped)
            .navigationTitle(title)
            #if os(iOS)
            .scrollContentBackground(.hidden)
            .background(DawnBackground())
            .navigationBarTitleDisplayMode(.inline)
            #endif
    }
}
