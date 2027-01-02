import AlondraAccount
import AlondraContract
import AlondraFeatures
import AlondraFeed
import AlondraNetworkReachability
import AlondraPairing
import AlondraTestSupport
import AlondraTransport
import AppKit
import Foundation
import SwiftUI
import Testing

private struct SigningInBrowser: AuthBrowser {
    let servers: AccountServers

    func authenticate(url: URL, callbackScheme: String, generation: Int) async throws -> URL {
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)!.queryItems!
        let values = Dictionary(uniqueKeysWithValues: items.map { ($0.name, $0.value!) })
        servers.signIn(nonce: values["nonce"]!)
        return URL(string: "com.bitomule.alondra:/oauth2redirect/keycloak?code=auth-code&state=\(values["state"]!)")!
    }
    func cancelAuthentication(generation: Int) async {}
}

@MainActor
private func waitUntil(attempts: Int = 300, _ condition: @MainActor () -> Bool) async throws {
    for _ in 0..<attempts where !condition() { try await Task.sleep(for: .milliseconds(10)) }
}

/// What stays on a phone when its app is closed: its files and its Keychain.
@MainActor
private struct Phone {
    let macs: [PairedMac]
    let network: PhoneNetwork
    let storage: URL
    let pairings: MemoryPairings
    let credential = MemoryCredential(RefreshCredential(token: "refresh"))

    init(_ macs: PairedMac..., at place: PhoneNetwork.Place = .home) throws {
        self.macs = macs
        network = PhoneNetwork(macs, at: place)
        storage = try TestFiles.directory()
        pairings = try MemoryPairings(macs.map(\.pairing))
        try pairings.select(ApprovedPairingID(macs[0].pairing))
    }

    func launch(_ servers: AccountServers) throws -> AccountSession {
        let auth = AuthSession(transport: servers, browser: SigningInBrowser(servers: servers), storage: credential, diagnostics: { _, _ in })
        let network = network
        let app = AccountSession(auth: auth, displayName: "iPhone", storageDirectory: storage, pairingStore: pairings,
            pairingTransport: servers, localNetwork: MemoryLocalNetworkAccess().access, browse: { AsyncStream { $0.finish() } },
            irohDialer: { network.endpoint($0) }, startsLive: true, keepsLastScreens: true)
        try TestFiles.beforeRemoval { try await app.stop() }
        try TestFiles.beforeRemoval { if servers.isSilent { servers.answer(.expired) } }
        return app
    }

    func openApp(_ servers: AccountServers = AccountServers(.account(PairedMac.owner))) async throws -> AccountSession {
        let app = try launch(servers)
        app.store.send(.appeared)
        try await waitUntil { app.services != nil }
        try #require(app.services != nil, "the app opened")
        return app
    }

    func close(_ app: AccountSession) async throws {
        await app.goIdle(pausingUpdates: true)
        try await app.stop()
    }

    /// Opened once at home with every screen drawn, so it knows the Mac's addresses, and closed.
    func usedAtHome(_ keys: [ViewKey] = [.home]) async throws {
        let app = try await openApp()
        for mac in app.macs {
            let connection = try #require(app.session(choice: mac.id))
            for key in keys {
                let screen = await Screen(key, of: connection)
                _ = try await screen.next()
            }
            try await waitUntil { connection.learnedIrohRoute?.addresses == [PairedMac.homeAddress] }
            try #require(connection.learnedIrohRoute?.addresses == [PairedMac.homeAddress])
        }
        try await close(app)
    }

    /// What there is on disk for any Mac, whatever it says.
    var savedFolders: [String] {
        (try? FileManager.default.contentsOfDirectory(atPath: storage.appending(path: "saved-screens").path)) ?? []
    }

    func savedFiles(of mac: PairedMac) -> [URL] {
        let files = FileManager.default.enumerator(at: storage.appending(path: "saved-screens"), includingPropertiesForKeys: nil)
        return (files?.allObjects as? [URL] ?? []).filter { file in
            (try? String(contentsOf: file, encoding: .utf8))?.contains(" of \(mac.id)") == true
        }
    }
}

@MainActor
private final class Screen {
    private var documents: AsyncThrowingStream<ViewFetch, any Error>.Iterator

    init(_ key: ViewKey, of connection: Connection) async {
        documents = await ViewsClient.live(session: connection.viewsFeed, sender: connection.viewActionSender, monitor: connection.monitor)
            .observe(key).makeAsyncIterator()
    }

    func next() async throws -> ViewDocument {
        var documents = documents
        defer { self.documents = documents }
        while let fetch = try await documents.next(isolation: #isolation) {
            if case .document(let document) = fetch { return document }
        }
        throw CancellationError()
    }
}

/// The screen an app that could not start shows, in a window whose phase and network the test moves.
@MainActor
private final class UnstartedScreen {
    @Observable
    final class Scene {
        var phase: ScenePhase
        init(_ phase: ScenePhase) { self.phase = phase }
    }

    private struct Root: View {
        let scene: Scene
        let app: AccountSession
        let network: AsyncStream<Bool>
        let hints: AsyncStream<Void>

        var body: some View {
            RestoreConnectionView(store: app.store, networkChanges: { network }, hints: { hints })
                .environment(\.scenePhase, scene.phase)
        }
    }

    let network: AsyncStream<Bool>.Continuation
    private let scene: Scene
    private let window: NSWindow

    init(_ app: AccountSession, in phase: ScenePhase, hints: AsyncStream<Void>) async {
        _ = NSApplication.shared
        scene = Scene(phase)
        let (changes, network) = AsyncStream<Bool>.makeStream()
        self.network = network
        window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 400, height: 700), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: Root(scene: scene, app: app, network: changes, hints: hints))
        window.orderFront(nil)
        await draw()
    }

    func move(to phases: ScenePhase...) async {
        for phase in phases {
            scene.phase = phase
            await draw()
        }
    }

    func close() { window.close() }

    private func draw() async {
        window.contentView?.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        try? await Task.sleep(for: .milliseconds(20))
    }
}

@MainActor
@Suite(.temporaryFiles)
struct LaunchTests {
    private let studio = PairedMac("mac-studio"), mini = PairedMac("mac-mini")

    // spec: phone-connection/launch/the-app-opens-with-its-saved-screens
    @Test func theAppOpensWithoutANetworkOnWhatItLastHad() async throws {
        let phone = try Phone(studio), before = Date()
        try await phone.usedAtHome([.home, .tasks, .card("a")])
        let closed = Date()
        await studio.forgetRequests()
        phone.network.move(to: .offline)

        let app = try await phone.openApp(AccountServers(.silent))
        let connection = try #require(app.services)

        for key in [ViewKey.home, .tasks, .card("a")] {
            let screen = await Screen(key, of: connection)
            let shown = try await screen.next()
            #expect(shown.title == studio.title(of: key.rawValue))
            let savedAt = try #require(shown.savedAt, "\(key.rawValue) is marked as saved")
            #expect((before...closed).contains(savedAt), "the time is the Mac's last answer, not this opening")
        }
        #expect(await studio.requests == [])
    }

    enum Chance: CaseIterable, Sendable { case opening, comingBack, unlocking, networkBack }

    // spec: phone-connection/connect/what-could-not-start-is-tried-again-on-the-next-event
    // spec: phone-connection/measurements/every-attempt-to-connect-leaves-the-time-of-each-part
    @Test(arguments: Chance.allCases)
    func whatCouldNotStartWithThePhoneLockedStartsByItselfAtTheNextChance(_ chance: Chance) async throws {
        let phone = try Phone(studio)
        phone.pairings.isLocked = true
        let app = try phone.launch(AccountServers(.account(PairedMac.owner)))
        app.store.send(.appeared)
        try await waitUntil { app.store.restoreProblem != nil }
        try #require(app.store.restoreProblem != nil)
        let unread = await app.measurements.all()
        #expect(unread.map(\.outcome) == [.failed])
        #expect(unread.first?.error == "PairingStoreError.keychain(-25308)")
        #expect(unread.first?.parts.map { Set($0.keys) } == [.pairings])

        let unlocked = Notification.Name("com.example.unlocked")
        NetworkReachability.shared.hint(on: unlocked)
        let screen = await UnstartedScreen(app, in: chance == .opening ? .background : .active,
                                           hints: chance == .unlocking ? NetworkReachability.shared.retryHints() : AsyncStream { _ in })
        defer { screen.close() }
        if chance == .comingBack { await screen.move(to: .inactive, .background) }
        if chance == .networkBack { screen.network.yield(false) }
        phone.pairings.isLocked = false
        #expect(app.services == nil)

        switch chance {
        case .opening, .comingBack: await screen.move(to: .inactive, .active)
        case .unlocking: NotificationCenter.default.post(name: unlocked, object: nil)
        case .networkBack: screen.network.yield(true)
        }

        try await waitUntil { app.services != nil }
        try #require(app.services != nil, "the person pressed nothing")
        await studio.heard { !$0.isEmpty }
        try await phone.close(app)
    }

    /// A phone that sleeps with its connection open leaves the Mac waiting for it, and comes back to
    /// a connection that is no longer there.
    // spec: phone-connection/saved-data/background-is-not-connected
    @Test func startedInTheBackgroundTheAppLeavesNoConnectionOpen() async throws {
        let phone = try Phone(studio)
        let app = try phone.launch(AccountServers(.account(PairedMac.owner)))
        await app.goIdle(pausingUpdates: true)
        app.store.send(.appeared)
        try await waitUntil { app.services != nil }
        let home = try await Screen(.home, of: #require(app.services))
        await studio.heard { !$0.isEmpty }
        try await waitUntil(attempts: 1_000) { phone.network.openConnections == 0 }
        #expect(phone.network.openConnections == 0, "what it asked is answered, so its connection closed")
        #expect(await studio.requests.filter { $0.hasPrefix("/changes") && !$0.contains("wait=0") } == [])

        await studio.change("home", to: "v2")
        await app.goLive()
        while try await home.next().version != "v2" {}
        #expect(phone.network.openConnections == 1)
        try await phone.close(app)
    }

    // spec: phone-connection/saved-data/background-is-not-connected
    @Test func leavingTheAppClosesTheConnectionAndComingBackAsksAtOnce() async throws {
        let phone = try Phone(studio)
        let app = try await phone.openApp()
        let home = try await Screen(.home, of: #require(app.services))
        _ = try await home.next()
        await studio.holding()
        #expect(phone.network.openConnections == 1)

        let left = Task { await app.goIdle(pausingUpdates: true) }
        try await waitUntil { phone.network.openConnections == 0 }
        try #require(phone.network.openConnections == 0, "the connection closed as the app left")
        await left.value
        await studio.forgetRequests()
        await studio.change("home", to: "v2")
        #expect(await studio.requests == [])

        await app.goLive()
        while try await home.next().version != "v2" {}
        #expect(await studio.requests.first { $0.hasPrefix("/changes") }?.contains("wait=0") == true)
        #expect(phone.network.openConnections == 1)
        try await phone.close(app)
    }

    // spec: phone-connection/launch/a-screen-is-saved-only-for-the-mac-it-came-from
    @Test func eachMacOpensWithItsOwnScreens() async throws {
        let phone = try Phone(studio, mini)
        try await phone.usedAtHome()
        try phone.pairings.select(ApprovedPairingID(mini.pairing))
        phone.network.move(to: .offline)

        let app = try await phone.openApp(AccountServers(.silent))
        let connection = try #require(app.services)
        #expect(connection.macID == mini.id)
        let home = await Screen(.home, of: connection)
        #expect(try await home.next().title == mini.title(of: "home"))
        let other = try #require(app.macs.first { $0.macID == studio.id }.flatMap { app.session(choice: $0.id) })
        let otherHome = await Screen(.home, of: other)
        #expect(try await otherHome.next().title == studio.title(of: "home"))
    }

    enum Loss: CaseIterable, Sendable { case signedOut, forgotten, refusedByTheMac }

    // spec: phone-connection/launch/saved-screens-go-when-this-phone-loses-the-right-to-them
    @Test(arguments: Loss.allCases)
    func nothingOfAMacStaysOnceThisPhoneLosesTheRightToIt(_ loss: Loss) async throws {
        let phone = try Phone(studio, mini)
        try await phone.usedAtHome()
        let app = try await phone.openApp()
        let home = try await Screen(.home, of: #require(app.services))
        _ = try await home.next()
        await studio.holding()
        #expect(!phone.savedFiles(of: studio).isEmpty)
        #expect(!phone.savedFiles(of: mini).isEmpty)

        switch loss {
        case .signedOut: app.store.send(.logout)
        case .forgotten: try await app.forgetMac(choice: #require(app.macs.first { $0.macID == studio.id }).id)
        case .refusedByTheMac: await studio.stopAccepting()
        }

        try await waitUntil { phone.savedFiles(of: studio).isEmpty }
        #expect(phone.savedFiles(of: studio) == [])
        if loss == .signedOut { try await waitUntil { phone.savedFiles(of: mini).isEmpty } }
        #expect(phone.savedFiles(of: mini).isEmpty == (loss == .signedOut), "the other Mac keeps its own unless its account left too")
        #expect(phone.savedFolders.count == (loss == .signedOut ? 0 : 1))
        withExtendedLifetime(home) {}
    }

    /// The app was closed after the last Mac left the phone and before its screens did.
    // spec: phone-connection/launch/saved-screens-go-when-this-phone-loses-the-right-to-them
    @Test func screensLeftBehindByAForgottenMacGoTheNextTimeTheAppOpens() async throws {
        let phone = try Phone(studio)
        try await phone.usedAtHome()
        #expect(phone.savedFolders.count == 1)
        try phone.pairings.modify { $0.removeRelayPairings() }

        let app = try phone.launch(AccountServers(.account(PairedMac.owner)))
        app.store.send(.appeared)
        try await waitUntil { phone.savedFolders.isEmpty }
        #expect(phone.savedFolders == [])
        #expect(app.services == nil)
    }

    // spec: iphone-duo/two-windows/the-connection-to-the-mac-lasts-while-a-window-is-in-front
    @Test(arguments: [(before: 2, stays: true), (before: 1, stays: false)])
    func theConnectionLastsWhileAWindowIsInFront(before: Int, stays: Bool) async throws {
        let phone = try Phone(studio), app = try await phone.openApp()
        let windows = (0..<before).map { _ in UUID() }
        for window in windows {
            app.windowCameToFront(window)
            await app.goLive()
        }
        let connection = try #require(app.services)
        try await waitUntil { connection.learnedIrohRoute?.addresses == [PairedMac.homeAddress] }
        try #require(phone.network.openConnections > 0)

        app.windowLeftFront(windows[0])
        await app.goIdle(pausingUpdates: true)
        try await waitUntil { (phone.network.openConnections > 0) == stays }
        #expect((phone.network.openConnections > 0) == stays)
    }

    // spec: phone-connection/launch/the-app-does-not-wait-for-the-account-server-to-open
    @Test func theAppOpensAndAsksTheMacWhileTheAccountServerDoesNotAnswer() async throws {
        let phone = try Phone(studio)
        try await phone.usedAtHome()
        await studio.forgetRequests()
        phone.network.move(to: .away)

        let servers = AccountServers(.silent)
        let app = try await phone.openApp(servers)
        let home = try await Screen(.home, of: #require(app.services))
        #expect(try await home.next().savedAt != nil)
        await studio.heard { !$0.isEmpty }
        #expect(servers.isSilent)
    }

    /// Opened again with the account server silent, and its queue drawn and current.
    private func openedBeforeItsAccountWasChecked(_ phone: Phone) async throws -> (AccountSession, AccountServers, Screen) {
        try await phone.usedAtHome()
        let servers = AccountServers(.silent)
        let app = try await phone.openApp(servers)
        let home = try await Screen(.home, of: #require(app.services))
        #expect(try await home.next().savedAt != nil)
        #expect(try await home.next().savedAt == nil, "the Mac confirmed it")
        await studio.holding()
        await studio.forgetRequests()
        return (app, servers, home)
    }

    // spec: phone-connection/launch/the-account-is-checked-behind-the-open-app
    @Test func theSameAccountChangesNothingAndNoScreenIsAskedAgain() async throws {
        let phone = try Phone(studio)
        let (app, servers, home) = try await openedBeforeItsAccountWasChecked(phone)
        let shown = try #require(app.services)
        let tasks = await Screen(.tasks, of: shown)
        _ = try await tasks.next()
        await studio.holding()
        await studio.forgetRequests()

        servers.answer(.account(PairedMac.owner))
        try await waitUntil { servers.asked.contains { $0.hasSuffix("/userinfo") } }
        #expect(servers.asked.contains { $0.hasSuffix("/userinfo") })
        await studio.change("home", to: "v2")

        #expect(try await home.next().version == "v2", "nothing else was drawn before")
        #expect(app.services === shown)
        #expect(!app.sessionExpired)
        #expect(await studio.reads == ["home"], "only what changed on the Mac was asked for")
        withExtendedLifetime(tasks) {}
    }

    // spec: phone-connection/launch/the-account-is-checked-behind-the-open-app
    @Test func anExpiredSessionAsksToSignInOverTheSavedScreens() async throws {
        let phone = try Phone(studio)
        let (app, servers, home) = try await openedBeforeItsAccountWasChecked(phone)
        let connection = try #require(app.services)
        #expect(!app.needsSignIn(for: connection))
        #expect(app.shownConnection(.connecting, for: connection) == .connecting)

        servers.answer(.expired)
        try await waitUntil { app.sessionExpired }

        let shown = ConnectionIndicators(app.shownConnection(.connected(.direct), for: connection), hasSavedData: !app.needsSignIn(for: connection))
        #expect(shown.cover == .lost(.sessionExpired))
        #expect(ConnectionProblem.sessionExpired.needsAction)
        withExtendedLifetime(home) {}
    }

    // spec: phone-connection/launch/the-account-is-checked-behind-the-open-app
    @Test func anotherAccountTakesTheFirstOnesMacsAndScreensOffThePhone() async throws {
        let phone = try Phone(studio)
        let (app, servers, home) = try await openedBeforeItsAccountWasChecked(phone)
        #expect(!phone.savedFiles(of: studio).isEmpty)

        servers.answer(.account("owner-b"))
        try await waitUntil { app.macs.isEmpty && phone.savedFiles(of: studio).isEmpty && app.store.phase == .signedOut }

        #expect(app.macs.isEmpty)
        #expect(app.services == nil)
        #expect(app.store.phase == .signedOut)
        #expect(phone.savedFiles(of: studio) == [])
        #expect(try phone.pairings.loadCollection().pairings.isEmpty)
        withExtendedLifetime(home) {}
    }

    // spec: phone-connection/launch/the-account-is-checked-behind-the-open-app
    @Test func signingInAsSomeoneElseNeverOpensTheFirstOnesMacs() async throws {
        let phone = try Phone(studio)
        let (app, servers, home) = try await openedBeforeItsAccountWasChecked(phone)
        servers.answer(.expired)
        try await waitUntil { app.sessionExpired }

        servers.answer(.account("owner-b"))
        servers.forgetRequests()
        app.store.send(.reauthenticate)
        try await waitUntil { app.store.phase == .signedOut && phone.savedFolders.isEmpty }

        #expect(app.store.phase == .signedOut)
        #expect(app.services == nil)
        #expect(phone.savedFolders == [])
        #expect(try phone.pairings.loadCollection().pairings.isEmpty)
        #expect(servers.asked.count { $0.hasSuffix("/userinfo") } == 1, "nothing of the first account opened, so there was nothing to check behind")
        withExtendedLifetime(home) {}
    }

    // spec: phone-connection/launch/at-home-the-phone-connects-without-the-relay
    @Test func atHomeThePhoneConnectsWithTheAddressesItLearnedAndNoServer() async throws {
        let phone = try Phone(studio)
        try await phone.usedAtHome()
        await studio.forgetRequests()
        phone.network.move(to: .homeWithoutRelay)

        let app = try await phone.openApp(AccountServers(.silent))
        await studio.heard { !$0.isEmpty }
        let connection = try #require(app.services)
        try await waitUntil { phone.network.dials.count == 1 }
        #expect(phone.network.dials.count == 1)
        try await connection.checkSettingsRoute()
        #expect(await connection.route() == .direct)
    }

    // spec: phone-connection/launch/away-from-home-the-addresses-of-the-home-network-delay-nothing
    @Test func awayFromHomeTheFirstAttemptGoesThroughTheRelay() async throws {
        let phone = try Phone(studio)
        try await phone.usedAtHome()
        await studio.forgetRequests()
        phone.network.move(to: .away)

        let app = try await phone.openApp()
        await studio.heard { !$0.isEmpty }
        let connection = try #require(app.services)
        try await connection.checkSettingsRoute()
        #expect(await connection.route() == .irohRelay)
        let only = try #require(phone.network.dials.first)
        #expect(phone.network.dials.count == 1)
        #expect(only.directAddresses == [PairedMac.homeAddress], "the address that does not answer here was tried beside the relay")
    }

    /// Dialing an address of the local network makes iOS ask the person for permission.
    @Test func addressesAreKeptOnlyOnceTheMacWasReachedWithoutTheRelay() async throws {
        let phone = try Phone(studio, at: .away)
        let app = try await phone.openApp()
        await studio.heard { $0.contains("/routes") }
        await studio.holdingAfterOpening(.home, of: try #require(app.services))
        try await phone.close(app)
        let route = try #require(try phone.pairings.load()?.irohRoute)
        #expect(route.relay == URL(string: "https://iroh.example.com"))
        #expect(route.addresses == [])
    }

    // spec: phone-connection/measurements/opening-the-app-leaves-the-time-until-the-mac-s-first-screen
    @Test func openingTheAppLeavesTheTimeOfEachPartUntilItsFirstScreen() async throws {
        let phone = try Phone(studio)
        let app = try phone.launch(AccountServers(.account(PairedMac.owner)))
        app.appOpened()
        app.store.send(.appeared)
        try await waitUntil { app.services != nil }
        let connection = try #require(app.services)
        let openings = await connection.viewsFeed.openings
        openings.tapped(.home)
        let screen = await Screen(.home, of: connection)
        _ = try await screen.next()
        openings.drawn(.home)
        try await phone.close(app)

        let opening = await app.measurements.all().filter { $0.kind == ConnectionMeasurement.appOpeningKind }
        #expect(opening.map(\.screen) == ["home"])
        let parts = try #require(opening.first?.parts)
        for part in [ScreenPart.pairings, .findMac, .dial, .hello, .draw] { #expect(parts[part] != nil, "\(part)") }
    }

    // spec: phone-connection/launch/opening-a-screen-asks-the-mac-for-it-once
    @Test(arguments: [ViewKey.home, .tasks, .card("a"), .task("a")])
    func aScreenOpenedForTheFirstTimeIsAskedForOnce(_ key: ViewKey) async throws {
        let phone = try Phone(studio)
        let app = try await phone.openApp()
        let screen = try await Screen(key, of: #require(app.services))
        #expect(try await screen.next().title == studio.title(of: key.rawValue))
        await studio.holding()
        #expect(await studio.reads == [key.rawValue])
        #expect(await studio.requests.filter { $0.hasPrefix("/views/") }.allSatisfy { $0.contains("capabilities=model_selection") },
                "the only answer is already the one that says all this app understands")
    }
}

private extension Connection {
    func checkSettingsRoute() async throws { _ = try await api.send(.data(.get, path: ["routes"])) }
}

private extension PairedMac {
    func holdingAfterOpening(_ key: ViewKey, of connection: Connection) async {
        let screen = await Screen(key, of: connection)
        _ = try? await screen.next()
        await holding()
    }
}

private extension AccountServers {
    var isSilent: Bool { current == .silent }
}
