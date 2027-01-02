// implements: app-resend
// implements: phone-connection
// implements: phone-connection/launch
import AlondraTransport
import AlondraContract
import AlondraNetworkReachability
import AlondraNotifications
import AlondraPairing
import AlondraFeed
import CryptoKit
import Foundation

private protocol FeedOperations: OperationAPI {
    func deactivate() async
}

extension RoutedSession: FeedOperations {}
extension LoopbackSession: FeedOperations {}

/// One approved service identity. Shipping presentation reads only server Views.
public actor Connection {
    public let api: AlondraAPIClient
    public let viewsFeed: FeedSession
    public let viewActionSender: ViewActionSender
    /// Whether this Mac is answering, decided from every request to it.
    public nonisolated let monitor: ConnectionMonitor
    private let operations: any FeedOperations
    private let account: RelayAccount?
    private let macName: String?
    private let irohRoute: IrohRouteHolder?
    private let savedScreens: SavedScreens?
    private var savedScreensTask: Task<Void, Never>?
    private var movesTask: Task<Void, Never>?
    private var carrierTask: Task<Void, Never>?
    private var accountCheckTask: Task<Void, Never>?
    /// The paired Mac's ID; nil for the Mac this app runs on.
    public nonisolated let macID: String?
    private var active = true
    /// Whether the app is in the foreground: it may come back while it is still leaving.
    private var live = false
    /// What was measured, written in order apart from the requests, and all of it before the connection ends.
    private let measured: AsyncStream<ConnectionMeasurement>.Continuation
    private let keepingMeasurements: Task<Void, Never>

    /// A Mac paired on the local network talks only directly. One paired with an account is
    /// reached over its iroh endpoint (with `irohDialer`), and directly only once Local Network
    /// access is allowed. `savedScreens` is where a device that keeps its last screens has them.
    /// Without `opensAtOnce` it connects only for each request, until `goLive()`.
    public init(approved: ApprovedServicePairing, auth: AuthSession, storageDirectory: URL? = nil,
                measurements: ConnectionMeasurements? = nil,
                localNetworkAllowed: @escaping @Sendable () -> Bool = { LocalNetworkAccess.standard.allowed },
                irohDialer: (@Sendable (IrohIdentity) -> any IrohDialer)? = nil,
                accountTransport: (any HTTPTransport)? = nil, savedScreens: URL? = nil, appOpening: AppOpening? = nil,
                opensAtOnce: Bool = true, stayAwake: @escaping IrohCarrier.StayAwake = { {} }) async throws {
        let signing = try P256.Signing.PrivateKey(rawRepresentation: approved.signingPrivateKey)
        let agreement = try P256.KeyAgreement.PrivateKey(rawRepresentation: approved.agreementPrivateKey)
        let macSigning = try approved.macSigningPublicKey()
        let macAgreement = try approved.macAgreementPublicKey()
        var name = URLComponents()
        name.scheme = "alondra-direct"
        name.host = approved.macID
        guard let server = approved.relayURL ?? name.url else { throw PairingError.invalidIdentity }
        let revision = try Self.credentialRevision(of: approved)
        let scope = EnvelopeJournalScope(relay: server, macID: approved.macID,
            deviceID: approved.deviceID, credentialRevision: revision)
        let journal = try storageDirectory.map { try EnvelopeJournal(scope: scope, directory: $0.appending(path: "operations")) }
        let intents = await Self.openIntents(in: storageDirectory, keyMaterial: approved.agreementPrivateKey,
            scope: ActionIntentScope(service: server.absoluteString + "/" + approved.macID,
                device: approved.deviceID, credentialRevision: revision))
        let http = DirectHTTP(transport: AlondraAPIClient.makeHTTPTransport())
        let router = DirectRouter(pinned: approved.pinnedIdentity, saved: approved.routes ?? [], http: http,
                                  network: { NetworkReachability.shared.signature })
        let direct = DirectSession(macID: approved.macID, deviceID: approved.deviceID, signing: signing,
            agreement: agreement, macSigning: macSigning, macAgreement: macAgreement, router: router, http: http, journal: journal)
        var account: RelayAccount?
        if let relayURL = approved.relayURL, approved.hasRelay {
            account = try RelayAccount(relay: relayURL, macID: approved.macID, deviceID: approved.deviceID, signing: signing,
                bearer: { try await auth.bearerToken() }, bearerRefusedForToken: { await auth.accessTokenRefused(ifMatches: $0) }, transport: accountTransport)
        }
        var iroh: RoutedSession.Iroh?
        var irohRoute: IrohRouteHolder?
        if let account, let irohDialer {
            let identity = IrohIdentity(pairingSigning: signing, macID: approved.macID)
            let route = IrohRouteHolder(endpoint: approved.irohEndpoint, route: approved.irohRoute)
            if localNetworkAllowed() { route.allowLocalDials() }
            let carrier = IrohCarrier(dialer: irohDialer(identity), macID: approved.macID, deviceID: approved.deviceID,
                signing: signing, known: { route.address }, address: {
                    guard let found = await account.macAddress(known: route.endpoint) else { return nil }
                    if route.endpoint == nil { route.learn(endpoint: found.endpointID) }
                    return IrohMacAddress(endpointID: found.endpointID, relay: found.relay, directAddresses: route.route.addresses)
                }, prepare: { mac in
                    try await account.bindIrohNode(identity)
                    route.admitted(by: mac.relay)
                }, stayAwake: stayAwake)
            iroh = RoutedSession.Iroh(session: DirectSession(macID: approved.macID, deviceID: approved.deviceID,
                signing: signing, agreement: agreement, macSigning: macSigning, macAgreement: macAgreement,
                iroh: carrier, journal: journal), carrier: carrier)
            irohRoute = route
        }
        let pairedWithAccount = approved.hasRelay
        let directAllowed: @Sendable () -> Bool = { !pairedWithAccount || localNetworkAllowed() }
        let routed = RoutedSession(iroh: iroh, direct: direct, router: router, account: account, directAllowed: directAllowed)
        self.init(operations: routed, server: server, deviceID: approved.deviceID, macName: approved.name,
                  macID: approved.macID, intents: intents, measurements: measurements, irohRoute: irohRoute,
                  isDirectOnly: !pairedWithAccount, account: account,
                  savedScreens: savedScreens?.appending(path: revision), appOpening: appOpening)
        followRevocation()
        if let carrier = iroh?.carrier {
            await follow(carrier)
            // Open the live connection before the first request; the background closes it.
            if opensAtOnce { await carrier.start() }
        }
    }

    public static func local(_ session: LoopbackSession, identity: LoopbackIdentityStore,
                             storageDirectory: URL? = nil, measurements: ConnectionMeasurements? = nil) async throws -> Connection {
        let revision = try await identity.credentialRevision()
        let material = try await identity.bindingSecret()
        let intents = await openIntents(in: storageDirectory, keyMaterial: material,
            scope: ActionIntentScope(service: session.base.absoluteString, device: "this-mac", credentialRevision: revision))
        return Connection(operations: session, server: session.base, deviceID: "mac", macName: nil,
                          macID: nil, intents: intents, measurements: measurements, irohRoute: nil, isDirectOnly: false)
    }

    /// Names this pairing's own files: another pairing with the same Mac never reads them.
    static func credentialRevision(of approved: ApprovedServicePairing) throws -> String {
        let signing = try P256.Signing.PrivateKey(rawRepresentation: approved.signingPrivateKey)
        let agreement = try P256.KeyAgreement.PrivateKey(rawRepresentation: approved.agreementPrivateKey)
        let binding = try JSONEncoder().encode([approved.macID, approved.deviceID, approved.ownerSub ?? "",
            signing.publicKey.rawRepresentation.base64EncodedString(), agreement.publicKey.rawRepresentation.base64EncodedString(),
            approved.macSigningKey, approved.macAgreementKey, String(approved.approvedAtMs)])
        return SHA256.hash(data: binding).map { String(format: "%02x", $0) }.joined()
    }

    /// Saved answers are this device's own business: whatever their store does, the Mac is still reached.
    private static func openIntents(in storageDirectory: URL?, keyMaterial: Data, scope: ActionIntentScope) async -> OpenedActionIntents? {
        guard let storageDirectory else { return nil }
        return await ViewActionIntentStore.openSettingAsideUnreadable(directory: storageDirectory.appending(path: "action-intents"),
            keyMaterial: keyMaterial, scope: scope)
    }

    public nonisolated var isLocal: Bool { operations is LoopbackSession }

    /// A route only the daemon on this Mac answers. Any other connection refuses it.
    public func local(_ route: LoopbackLocalRoute) async throws -> Data {
        guard let loopback = operations as? LoopbackSession else { throw OperationError.invalidConfiguration }
        try checkActive()
        return try await loopback.local(route)
    }

    /// A Mac paired on the local network, without an account.
    public nonisolated let isDirectOnly: Bool

    /// The path the last answered request took: this Mac, the LAN, the tailnet or iroh.
    public func route() async -> ConnectionRoute? {
        if isLocal { return .thisMac }
        return await (operations as? RoutedSession)?.route
    }

    /// Asks the Mac where it answers directly and starts trying what it says. Nothing is saved
    /// from it: an address is kept only after a sealed answer through it.
    public func learnRoutes() async throws {
        guard let routed = operations as? RoutedSession else { return }
        try checkActive()
        let reply = try JSONDecoder().decode(DirectRoutesReply.self, from: try await api.send(.data(.get, path: ["routes"])))
        if let endpoint = reply.irohEndpoint, let irohRoute {
            let moved = irohRoute.endpoint != endpoint
            irohRoute.learn(endpoint: endpoint)
            irohRoute.learn(addresses: reply.irohDirectAddresses)
            if moved { await routed.networkChanged() }
        }
        await routed.offer(reply.endpoints, from: .mac)
    }

    /// The Mac's iroh endpoint ID, once known: the pairing keeps it.
    public nonisolated var learnedIrohEndpoint: String? { irohRoute?.endpoint }

    /// What reached that endpoint, once something did: the pairing keeps it.
    public nonisolated var learnedIrohRoute: IrohRoute? { irohRoute?.route }

    /// The app came to the foreground: open the live connection to this Mac.
    public func goLive() async {
        guard active else { return }
        live = true
        await (operations as? RoutedSession)?.goLive()
        if live { await viewsFeed.wake() }
        accountCheckTask?.cancel()
        accountCheckTask = Task { [weak self] in _ = await self?.accountRemoved() }
    }

    /// The app went to the background: close the live connection; push still reaches this device.
    /// `pausingUpdates` also stops asking what changed: that question is always waiting for its
    /// answer, and a connection in use is not closed.
    public func goIdle(pausingUpdates: Bool) async {
        live = false
        viewsFeed.openings.appLeft()
        accountCheckTask?.cancel()
        if pausingUpdates { await viewsFeed.rest() }
        guard !live else { return }
        await (operations as? RoutedSession)?.goIdle()
    }

    /// Returns once the connection left in the background is closed, or the app is back.
    public func untilReleased() async {
        await (operations as? RoutedSession)?.untilReleased()
    }

    /// An address Bonjour found for this Mac on the current network: a hint, never saved as is.
    public func offerDiscovered(_ endpoint: DirectEndpoint) async {
        await (operations as? RoutedSession)?.offer([endpoint], from: .bonjour)
    }

    /// The addresses a sealed answer proved, the only ones the pairing keeps.
    public func provenEndpoints() async -> [DirectEndpoint] {
        await (operations as? RoutedSession)?.provenEndpoints() ?? []
    }

    /// The network changed or the app came back to the foreground.
    public func networkChanged() async {
        guard active else { return }
        await monitor.handle(.retrying)
        await (operations as? RoutedSession)?.networkChanged()
        await viewActionSender.retryNow()
        await viewsFeed.reconnect()
    }

    /// Something arrived from the Mac: whatever this device still has to tell it goes now.
    public func macReached() async {
        guard active else { return }
        await viewActionSender.retryNow()
    }

    private init(operations: any FeedOperations, server: URL, deviceID: String, macName: String?, macID: String?,
                 intents: OpenedActionIntents?, measurements: ConnectionMeasurements?, irohRoute: IrohRouteHolder?,
                 isDirectOnly: Bool, account: RelayAccount? = nil, savedScreens: URL? = nil, appOpening: AppOpening? = nil) {
        self.operations = operations
        self.account = account
        self.isDirectOnly = isDirectOnly
        self.macName = macName
        self.irohRoute = irohRoute
        self.macID = macID
        let local = operations is LoopbackSession
        let monitor = ConnectionMonitor { error in
            ConnectionClassifier.problem(for: error, local: local, networkOffline: NetworkReachability.shared.isOffline,
                                         macName: macName)
        }
        self.monitor = monitor
        let mac = ConnectionMeasurement.macReference(macID)
        let (toKeep, measured) = AsyncStream<ConnectionMeasurement>.makeStream()
        self.measured = measured
        keepingMeasurements = Task(priority: .utility) {
            for await measurement in toKeep { await measurements?.record(measurement) }
        }
        let monitored = MonitoredOperations(operations, monitor: monitor, route: {
            local ? .thisMac : await (operations as? RoutedSession)?.route ?? .localNetwork
        }, record: { observation in
            measured.yield(ConnectionMeasurement(observation, at: Date(), mac: mac, network: Connection.currentNetwork))
        })
        let openings = ScreenOpenings(app: appOpening, record: { opened in
            measured.yield(ConnectionMeasurement(opened, at: Date(), mac: mac, network: Connection.currentNetwork))
        })
        api = AlondraAPIClient(serviceURL: server, deviceID: deviceID, operations: monitored)
        #if os(macOS)
        let client: ViewClient = .mac
        #else
        let client: ViewClient = .ios
        #endif
        let preferred = Locale.preferredLanguages.first?.split(separator: "-").first.map(String.init) ?? "en"
        let sender = ViewActionSender(transport: api, intents: intents?.store, setAside: intents?.setAside ?? SetAsideNotice())
        viewActionSender = sender
        let lang = preferred == "es" ? "es" : "en"
        let screens = savedScreens.map { SavedScreens(directory: $0, lang: lang) }
        self.savedScreens = screens
        viewsFeed = FeedSession(transport: api, client: client, lang: lang, openings: openings,
            saved: screens, asksOfferFirst: true, mayAskAhead: Self.mayAskAhead,
            reconcileActions: { epoch, isCurrent in
                await sender.reconcilePending(dataEpoch: epoch, isCurrent: isCurrent)
                if await isCurrent() { await sender.resumeDeliveries(dataEpoch: epoch) }
            })
        Task { await monitor.follow(network: NetworkReachability.shared.changes()) }
        let feed = viewsFeed
        Task {
            for await _ in await feed.reconnections() { await sender.retryNow() }
        }
        let moves = NetworkReachability.shared.moves()
        Task {
            for await _ in moves { await sender.retryNow() }
        }
    }

    @Sendable private static func mayAskAhead() -> Bool {
        #if os(iOS)
        NetworkReachability.shared.use.allowsAskingAhead(lowPower: ProcessInfo.processInfo.isLowPowerModeEnabled)
        #else
        false
        #endif
    }

    static var currentNetwork: ConnectionMeasurement.NetworkSnapshot {
        .init(interface: NetworkReachability.shared.interfaceKind, radio: RadioAccess.current)
    }

    /// The live connection's path shows as soon as iroh changes it, and how long it took to
    /// open is measured once per return to the foreground.
    private func follow(_ carrier: IrohCarrier) async {
        let moves = NetworkReachability.shared.moves()
        movesTask = Task { [weak self] in
            for await _ in moves {
                guard let routed = await self?.operations as? RoutedSession else { return }
                await routed.networkMoved()
            }
        }
        let monitor = monitor
        let mac = ConnectionMeasurement.macReference(macID)
        let viewsFeed = viewsFeed
        let measured = measured
        let (events, observed) = AsyncStream<(IrohCarrier.Event, at: ContinuousClock.Instant)>.makeStream()
        await carrier.observe { observed.yield(($0, at: .now)) }
        await carrier.observeAttempts {
            viewsFeed.openings.connecting($0.spans)
            measured.yield(.attempted($0, at: Date(), mac: mac, network: Connection.currentNetwork))
        }
        let irohRoute = irohRoute
        carrierTask = Task {
            for await (event, instant) in events {
                if event.isDirect { irohRoute?.allowLocalDials() }
                switch event {
                case let .connected(route, after):
                    await viewsFeed.catchUp(since: instant)
                    record(route, after, inBackground: false)
                case let .connectedOnDemand(route, after):
                    record(route, after, inBackground: true)
                case let .routeChanged(route):
                    await monitor.handle(.routeChanged(route))
                case .lost:
                    await monitor.handle(.transportLost)
                case let .recovered(route):
                    await viewsFeed.catchUp(since: instant)
                    await monitor.handle(.transportRecovered(route ?? .irohRelay))
                case .released:
                    await monitor.handle(.released)
                }
            }
        }
        @Sendable func record(_ route: ConnectionRoute?, _ after: Duration, inBackground: Bool) {
            measured.yield(.connected(after: after, route: route, at: Date(), mac: mac, network: Self.currentNetwork,
                                      inBackground: inBackground))
        }
    }

    /// What the Mac sent goes from this device once it says it no longer accepts it.
    private func followRevocation() {
        guard let savedScreens else { return }
        let monitor = monitor
        savedScreensTask = Task {
            for await _ in await monitor.refusals() { await savedScreens.erase() }
        }
    }

    public func deactivate() async {
        active = false
        savedScreensTask?.cancel()
        movesTask?.cancel()
        carrierTask?.cancel()
        accountCheckTask?.cancel()
        await accountCheckTask?.value
        accountCheckTask = nil
        let refused = await monitor.refused
        await monitor.stop()
        await viewActionSender.stop()
        await viewsFeed.stop()
        // Closed before the task that follows its refusals got to it.
        if refused { await savedScreens?.erase() } else { await savedScreens?.finish() }
        await operations.deactivate()
        measured.finish()
        await keepingMeasurements.value
    }

    public func retryViewsConnection() async {
        guard active else { return }
        await networkChanged()
    }

    public func checkActive() throws {
        guard active else { throw CancellationError() }
    }

    public func accountRemoved() async -> Bool {
        guard active, let account else { return false }
        let removed = await account.removedFromAccount()
        guard active else { return false }
        return removed
    }

    public func checkSettingsConnection() async throws {
        try checkActive()
        _ = try await api.send(.data(.get, path: ["capabilities"]))
        try checkActive()
    }

    public nonisolated func connectionProblem(for error: any Error) -> ConnectionProblem {
        ConnectionClassifier.problem(for: error, local: isLocal, networkOffline: NetworkReachability.shared.isOffline,
                                     macName: macName)
    }

    public func uploadAttachment(_ data: Data, name: String, transferID: UUID,
                                 progress: @escaping @Sendable (Double) -> Void = { _ in }) async throws -> ViewUploadedAttachment {
        try checkActive()
        let stored = try await api.uploadViewAttachment(data, name: name, transferID: transferID, progress: progress)
        try checkActive()
        return stored
    }

    public func notificationClient(identity: String, binding: NotificationPayload.Binding) -> NotificationClient {
        NotificationClient(identity: identity, binding: binding, register: { token, environment, quietStart, quietEnd, revision in
            try await self.checkActive()
            try await self.api.registerServicePush(token: token, environment: environment, binding: binding.value,
                                                   preferencesRevision: revision, quietStart: quietStart, quietEnd: quietEnd)
            try await self.checkActive()
        }, submit: { request in
            do {
                try await self.checkActive()
                let response = try await self.viewActionSender.sendNow(request)
                try await self.checkActive()
                if response.outcome == .noLongerAvailable { return .noLongerPending }
                return .sent(response)
            } catch is AnswerKeptForLater {
                return .kept(request)
            } catch is AnswerNotSent {
                return .failed(String(localized: "Couldn’t reach your Mac. Open Alondra to answer."))
            } catch {
                guard (try? await self.checkActive()) != nil else { return .failed(String(localized: "Service is no longer active")) }
                return .uncertain
            }
        }, arrival: { request in
            await self.viewActionSender.arrival(of: request)
        }, registerActivity: { registration in
            try await self.checkActive()
            try await self.api.registerActivity(registration)
        }, unregisterActivity: { phoneID in
            try await self.checkActive()
            try await self.api.unregisterActivity(phoneID: phoneID)
        }, giveActivityKey: { publicKey in
            try await self.checkActive()
            try await self.api.giveActivityKey(publicKey)
        })
    }
}
