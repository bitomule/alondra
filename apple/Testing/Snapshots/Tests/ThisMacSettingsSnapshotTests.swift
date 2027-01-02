import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import UIKit
import XCTest

/// «This Mac's settings» on the iPhone, its folder browser, and the first screen before any Mac shows up.
@MainActor
final class ThisMacSettingsSnapshotTests: XCTestCase {
    private let client = MacSettingsClient(load: { throw CancellationError() }, save: { _ in throw CancellationError() },
                                           folders: { _ in throw CancellationError() })

    private func settings(relay: Bool = true, error: String? = nil) -> StoreOf<MacSettingsFeature> {
        var state = MacSettingsFeature.State(id: UUID(), macName: "MacBook Pro de Alice", client: client, settings: MacSettings(
            projectsRoot: "/Users/david/Projects",
            candidates: [.init(path: "/Users/david/Projects", repos: 63), .init(path: "/Users/david/Developer", repos: 4),
                         .init(path: "/Users/david/Backups", repos: 1)],
            relay: .init(on: relay)))
        state.error = error
        return Store(initialState: state) { EmptyReducer<MacSettingsFeature.State, MacSettingsFeature.Action>() }
    }

    private func screen(_ store: StoreOf<MacSettingsFeature>) -> some View {
        NavigationStack {
            ThisMacSettingsView(store: store)
                .scrollContentBackground(.hidden)
                .background(DawnBackground())
                .navigationBarTitleDisplayMode(.inline)
        }
    }

    func test_thisMacSettings() {
        let store = settings()
        assertScreen(inWindow: true) { ScreenFrame(height: 852) { screen(store) } }
    }

    func test_thisMacSettings_relayOffAndARefusedFolder() {
        let store = settings(relay: false, error: "~/notes is a file, not a folder.")
        assertScreen(inWindow: true) { ScreenFrame(height: 852) { screen(store) } }
    }

    private func paired(status: MacStatus, loaded: Bool) -> StoreOf<MacSettingsFeature> {
        var state = MacSettingsFeature.State(id: UUID(), macName: "MacBook Pro de Alice", client: client, status: status, canForget: true)
        if loaded {
            state.settings = MacSettings(projectsRoot: "/Users/david/Projects",
                                         candidates: [.init(path: "/Users/david/Projects", repos: 63)], relay: .init(on: true))
        } else {
            state.problem = .unexpected
        }
        return Store(initialState: state) { EmptyReducer<MacSettingsFeature.State, MacSettingsFeature.Action>() }
    }

    func test_pairedMac_connectedWithForget() {
        let store = paired(status: .route(.direct), loaded: true)
        assertScreen(inWindow: true) { ScreenFrame(height: 852) { screen(store) } }
    }

    func test_pairedMac_disconnectedWithForget() {
        let store = paired(status: .problem(.macNotAnswering), loaded: false)
        assertScreen(inWindow: true) { ScreenFrame(height: 852) { screen(store) } }
    }

    func test_pairedMac_settingsUnreadableWhileConnectedStillOffersForget() {
        let store = paired(status: .route(.direct), loaded: false)
        assertScreen(inWindow: true) { ScreenFrame(height: 852) { screen(store) } }
    }

    private func direct(_ direct: DirectConnection) -> some View {
        NavigationStack {
            Form { DirectConnectionSection(direct: direct) }
                .scrollContentBackground(.hidden)
                .background(DawnBackground())
                .navigationTitle(Text(verbatim: "MacBook Pro de Alice"))
                .navigationBarTitleDisplayMode(.inline)
        }
    }

    private let relayOnly = DirectConnection(
        verdict: .relayOnly, reasons: [.routerOffersNoMapping, .noIpv6], portMapping: .init(), publicIpv4: "203.0.113.7",
        nat: .easy, port: 47811, lanIp: "192.168.1.20", sessions: .init(lan: 3, internet: 0, relay: 5))

    func test_directConnection_relayOnlyWithTheRouterGuide() {
        assertScreen(inWindow: true) { ScreenFrame(height: 1240) { direct(relayOnly) } }
    }

    func test_directConnection_reachable() {
        let reachable = DirectConnection(
            verdict: .reachable, confirmed: true, portMapping: .init(upnp: true, mapped: "203.0.113.7:61022"),
            publicIpv4: "203.0.113.7", publicIpv6: "2001:db8::7", nat: .easy, port: 47811, lanIp: "192.168.1.20",
            sessions: .init(lan: 2, internet: 4, relay: 1))
        assertScreen(inWindow: true) { ScreenFrame(height: 852) { direct(reachable) } }
    }

    private let localNetworkDenied = DirectConnection(
        verdict: .relayOnly, reasons: [.localNetworkDenied], portMapping: .init(), publicIpv4: "203.0.113.7",
        nat: .easy, port: 47811, lanIp: "192.168.1.20", sessions: .init(lan: 0, internet: 0, relay: 4))

    func test_directConnection_localNetworkDenied() {
        assertScreen(inWindow: true) { ScreenFrame(height: 1240) { direct(localNetworkDenied) } }
    }

    func test_directConnection_checking() {
        assertScreen(inWindow: true) {
            ScreenFrame(height: 852) { direct(DirectConnection(verdict: .checking, port: 47811)) }
        }
    }

    private func browser() -> StoreOf<FolderBrowserFeature> {
        let listing = FolderListing(path: "/Users/david/Work", parent: "/Users/david", folders: [
            .init(name: "alondra", path: "/Users/david/Work/alondra", repo: true, repos: 0),
            .init(name: "clients", path: "/Users/david/Work/clients", repo: false, repos: 7),
            .init(name: "notes", path: "/Users/david/Work/notes", repo: false, repos: 0),
        ])
        return Store(initialState: FolderBrowserFeature.State(client: client, listing: listing)) {
            EmptyReducer<FolderBrowserFeature.State, FolderBrowserFeature.Action>()
        }
    }

    func test_folderBrowser() {
        let store = browser()
        assertScreen(inWindow: true) { ScreenFrame(height: 852) { NavigationStack { FolderBrowserView(store: store) } } }
    }

    private func lookingForMacs() -> StoreOf<SignInFeature> {
        var state = SignInFeature.State(additionalMac: false)
        state.phase = .signedOut
        state.path = .localNetwork
        return Store(initialState: state) { EmptyReducer<SignInFeature.State, SignInFeature.Action>() }
    }

    func test_findMac_noMacYet() {
        let store = lookingForMacs()
        assertScreen(inWindow: true, pixelPrecision: nativeLabelPixelPrecision) { ScreenFrame(height: 852) { SignInView(store: store, demo: {}) } }
    }
}
