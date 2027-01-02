// implements: app-resend
// implements: phone-connection
// implements: phone-connection/launch
// implements: phone-connection/measurements
import AlondraContract
import CryptoKit
import Foundation

/// One live iroh connection to one paired Mac, kept open while the app is in the foreground. In
/// the background a request opens one for itself, which closes once nothing has used it for
/// `lingerAfterUse`. Each request is one stream on it: the sealed envelope goes out, the Mac's
/// answer comes back. See docs/iroh-protocol.md.
public actor IrohCarrier: EnvelopeCarrier {
    public enum Event: Sendable, Equatable {
        /// Connected for the first time since `start()`, this long after it.
        case connected(ConnectionRoute?, after: Duration)
        /// Connected in the background for a request, this long after it asked.
        case connectedOnDemand(ConnectionRoute?, after: Duration)
        case routeChanged(ConnectionRoute)
        case lost
        /// Connected again after a `lost`.
        case recovered(ConnectionRoute?)
        /// The app left the foreground and holds no connection any more. Nothing failed.
        case released

        /// The connection goes to the Mac without the relay.
        public var isDirect: Bool {
            switch self {
            case .connected(.direct, _), .connectedOnDemand(.direct, _), .routeChanged(.direct), .recovered(.direct): true
            default: false
            }
        }
    }

    private let dialer: any IrohDialer
    private let macID: String
    private let deviceID: String
    private let signing: P256.Signing.PrivateKey
    private let known: @Sendable () -> IrohMacAddress?
    private let address: @Sendable () async -> IrohMacAddress?
    private let prepare: @Sendable (IrohMacAddress) async throws -> Void
    private let connectWait: Duration
    private let dialTimeout: Duration
    private let attemptTimeouts: [Duration]
    private let rebindAfterFailures: Int
    private let lingerAfterUse: Duration
    private let stayAwake: StayAwake
    private var letSleep: (@Sendable () -> Void)?
    private let retryDelays: [Duration]
    private let silenceLimit: Duration
    private let clock = ContinuousClock()
    private let now: @Sendable () -> ContinuousClock.Instant
    private var observer: (@Sendable (Event) -> Void)?
    private var link: (any IrohLink)?
    private var currentRoute: ConnectionRoute?
    private var keeper: Task<Void, Never>?
    private var generation = 0
    private var connectingNow = false
    private var waiters: [UUID: CheckedContinuation<(any IrohLink)?, Never>] = [:]
    private var running = false
    private var startedAt: ContinuousClock.Instant?
    private var prepared: IrohMacAddress?
    private var shut = false
    private var onDemandDial: Task<(any IrohLink)?, Never>?
    private var wasLost = false
    private var inUse = 0
    private var linger: Task<Void, Never>?
    private var leaving: [CheckedContinuation<Void, Never>] = []
    /// The one attempt to connect being made, from its dial until its hello is answered.
    private var attempt: UUID?
    private var endpointDialed = false
    /// The connection was let go in the background: its endpoint may have died while the app slept.
    private var endpointSlept = false
    private var lastHeard: ContinuousClock.Instant?
    /// What the latest attempts to connect spent their time on, for the requests that waited for them.
    private var connecting: [RequestTrace.Span] = []
    private static let connectingKept = 12
    /// The part each attempt still under way is in, and since when.
    private var phases: [UUID: (part: ScreenPart, since: ContinuousClock.Instant)] = [:]
    private var attemptSpans: [UUID: [RequestTrace.Span]] = [:]
    private var attemptObserver: (@Sendable (IrohAttempt) -> Void)?

    /// Keeps the app running until what it returns is called. A request made in the background holds
    /// it until its connection is closed: a phone that sleeps before leaves the Mac waiting for it.
    public typealias StayAwake = @Sendable () -> @Sendable () -> Void

    /// `silenceLimit` is how long the Mac keeps a connection it hears nothing on (QUIC's idle timeout).
    /// `prepare` runs before dialing an address that goes through the relay: the iroh relay
    /// admits only endpoints the Alondra relay knows. `known` is where the Mac answered before, by a
    /// relay that already admitted this device: it is dialed at once, without either.
    public init(dialer: any IrohDialer, macID: String, deviceID: String, signing: P256.Signing.PrivateKey,
                known: @escaping @Sendable () -> IrohMacAddress? = { nil },
                address: @escaping @Sendable () async -> IrohMacAddress?,
                prepare: @escaping @Sendable (IrohMacAddress) async throws -> Void = { _ in },
                connectWait: Duration = .seconds(5), dialTimeout: Duration = .seconds(10),
                attemptTimeouts: [Duration] = [.seconds(4), .seconds(6)], rebindAfterFailures: Int = 3,
                lingerAfterUse: Duration = .seconds(3), stayAwake: @escaping StayAwake = { {} },
                retryDelays: [Duration] = [.seconds(5)],
                silenceLimit: Duration = .seconds(30),
                now: @escaping @Sendable () -> ContinuousClock.Instant = { ContinuousClock.now }) {
        self.dialer = dialer
        self.macID = macID
        self.deviceID = deviceID
        self.signing = signing
        self.known = known
        self.address = address
        self.prepare = prepare
        self.connectWait = connectWait
        self.dialTimeout = dialTimeout
        self.attemptTimeouts = attemptTimeouts
        self.rebindAfterFailures = rebindAfterFailures
        self.lingerAfterUse = lingerAfterUse
        self.stayAwake = stayAwake
        self.retryDelays = retryDelays
        self.silenceLimit = silenceLimit
        self.now = now
    }

    public func observe(_ observer: @escaping @Sendable (Event) -> Void) {
        self.observer = observer
    }

    /// Tells every attempt to connect as it ends, also those that connect nothing.
    public func observeAttempts(_ observer: @escaping @Sendable (IrohAttempt) -> Void) {
        attemptObserver = observer
    }

    /// The path the live connection uses, nil without one.
    public var route: ConnectionRoute? { liveLink == nil ? nil : currentRoute }

    public var isConnected: Bool { liveLink != nil }

    var isConnecting: Bool { connectingNow }

    var requestsWaitingForConnection: Int { waiters.count }

    /// The app came to the foreground: connect now and stay connected. A connection a request
    /// opened in the background is kept, unless the Mac has already given it up while the app slept.
    public func start() {
        guard !running, !shut else { return }
        running = true
        finishLeaving()
        letGoOfASilentLink()
        linger?.cancel()
        linger = nil
        startedAt = liveLink == nil ? clock.now : nil
        if onDemandDial != nil {
            connectingNow = true
        } else if !connectingNow {
            keepConnected()
        }
    }

    /// Requests already using or opening a connection finish before it becomes idle.
    public func stop() async {
        running = false
        startedAt = nil
        if !shut, inUse > 0 {
            if liveLink == nil { observer?(.released) }
            if !connectingNow, link == nil, let keeper {
                keeper.cancel()
                self.keeper = nil
                generation += 1
            }
            return
        }
        keeper?.cancel()
        keeper = nil
        linger?.cancel()
        linger = nil
        generation += 1
        connectingNow = false
        startedAt = nil
        resolveWaiters(nil)
        endpointSlept = true
        let closing = link
        link = nil
        currentRoute = nil
        observer?(.released)
        await closing?.close()
        finishLeaving()
    }

    /// Returns once the connection the app left behind is closed, or the app is back. Until then
    /// the app must stay awake: a phone that sleeps before closing leaves the Mac waiting for it.
    public func untilReleased() async {
        guard !running, !shut, liveLink != nil || inUse > 0 else { return }
        await withCheckedContinuation { leaving.append($0) }
    }

    private func finishLeaving() {
        let finished = leaving
        leaving.removeAll()
        for continuation in finished { continuation.resume() }
        letSleep?()
        letSleep = nil
    }

    private func letGoOfASilentLink() {
        guard let silent = link, let lastHeard, lastHeard.duration(to: clock.now) > silenceLimit else { return }
        link = nil
        currentRoute = nil
        endpointSlept = true
        observer?(.released)
        Task { await silent.close() }
    }

    /// The network changed: the connection migrates by itself, but a reconnect waiting out a
    /// failure goes now.
    public func networkChanged() {
        guard running, liveLink == nil, !connectingNow else { return }
        keepConnected()
    }

    /// The device moved to another network (Wi-Fi to mobile data, or back). A connection made
    /// on the old network keeps the path it had, so it is replaced at once by one that looks for
    /// paths on the new network; a read cut off by the switch goes again on the new connection.
    public func networkMoved() async {
        guard running else { return }
        let old = link
        link = nil
        currentRoute = nil
        endpointSlept = false
        renewEndpoint()
        keepConnected()
        await old?.close()
    }

    public func shutdown() async {
        shut = true
        await stop()
        await dialer.shutdown()
    }

    func deliver(_ bytes: @escaping SealedBytes, open: @escaping @Sendable (Envelope) throws -> APIResponse, mutation: Bool,
                 timeout: Duration, attempts: Int, lifetime: DirectSessionLifetime) async throws -> CarrierAnswer {
        var reconnected = false
        for attempt in 0..<max(attempts, 2) {
            try MutationScope.check()
            guard lifetime.isActive else { throw CancellationError() }
            inUse += 1
            if !running, letSleep == nil { letSleep = stayAwake() }
            defer { release() }
            let asked = now()
            let ready = await readyLink()
            RequestTrace.current?.add(connectingParts(since: asked))
            guard let link = ready else { throw IrohCarrierError.unavailable }
            try MutationScope.check()
            guard let body = try await bytes(false) else { return .unknown }
            try MutationScope.check()
            let reply: Data
            do {
                reply = try await Deadline.run(within: timeout) {
                    try await link.exchange(body, answerLimit: DirectHTTP.maxResponse + 64)
                }
            } catch IrohLinkError.notSent {
                drop(link)
                if reconnected { throw IrohCarrierError.unavailable }
                reconnected = true
                continue
            } catch is CancellationError {
                throw CancellationError()
            } catch {
                guard lifetime.isActive else { throw CancellationError() }
                if link.isClosed || (error as? IrohLinkError) == .noAnswer {
                    drop(link)
                    if !mutation, !reconnected {
                        reconnected = true
                        continue
                    }
                }
                if mutation { return .unknown }
                if attempt + 1 < attempts { continue }
                throw IrohCarrierError.noAnswer
            }
            if link === self.link { lastHeard = clock.now }
            guard lifetime.isActive else { throw CancellationError() }
            return try RequestTrace.measure(.open) { try Self.answer(reply, open: open, mutation: mutation) }
        }
        throw IrohCarrierError.unavailable
    }

    static func answer(_ reply: Data, open: (Envelope) throws -> APIResponse, mutation: Bool) throws -> CarrierAnswer {
        struct Answer: Decodable {
            let response: Envelope?
            let revoked: Envelope?
            let error: String?
            let mac_now_ms: UInt64?
        }
        guard let answer = try? JSONDecoder().decode(Answer.self, from: reply) else {
            if mutation { return .unknown }
            throw IrohCarrierError.noAnswer
        }
        // The connection itself proves the Mac's iroh key, but only the pinned keys prove the answer.
        if let envelope = answer.response ?? answer.revoked {
            guard let response = try? open(envelope) else {
                if mutation { return .unknown }
                throw IrohCarrierError.noAnswer
            }
            return .sealed(envelope, response)
        }
        switch answer.error {
        case "idempotency_conflict": throw SealedRequestError.operationIdentityConflict
        case "expired": return .late(macNowMilliseconds: answer.mac_now_ms)
        case "rejected": return .plain(.completed(status: 400, body: reply))
        case let code?: throw IrohCarrierError.refused(code)
        case nil:
            if mutation { return .unknown }
            throw IrohCarrierError.noAnswer
        }
    }

    private func connectingParts(since asked: ContinuousClock.Instant) -> [RequestTrace.Span] {
        let until = now()
        let underWay = phases.values.map { RequestTrace.Span(part: $0.part, start: $0.since, end: until) }
        return (connecting + underWay).filter { $0.end > asked }.map { .init(part: $0.part, start: max($0.start, asked), end: $0.end) }
    }

    /// Ends the part `attempt` was in, and starts `next` when there is one.
    private func enter(_ next: ScreenPart?, _ attempt: UUID) {
        let ended = phases.removeValue(forKey: attempt), at = now()
        if let next { phases[attempt] = (next, at) }
        guard let ended else { return }
        let span = RequestTrace.Span(part: ended.part, start: ended.since, end: at)
        attemptSpans[attempt, default: []].append(span)
        connecting.append(span)
        if connecting.count > Self.connectingKept { connecting.removeFirst(connecting.count - Self.connectingKept) }
    }

    private var liveLink: (any IrohLink)? {
        guard let link, !link.isClosed else { return nil }
        return link
    }

    /// The live connection, or the one being made if it is ready within `connectWait`; a
    /// reconnect waiting out a failure goes now. In the background, one opened for this request.
    private func readyLink() async -> (any IrohLink)? {
        if let liveLink { return liveLink }
        guard !shut else { return nil }
        if let onDemandDial { return await onDemandDial.value }
        guard running || (keeper != nil && connectingNow) else { return await onDemandLink() }
        if !connectingNow { keepConnected() }
        let id = UUID()
        let wait = connectWait
        return await withCheckedContinuation { continuation in
            waiters[id] = continuation
            Task {
                try? await Task.sleep(for: wait)
                self.expire(id)
            }
        }
    }

    private func onDemandLink() async -> (any IrohLink)? {
        let dial: Task<(any IrohLink)?, Never>
        if let onDemandDial {
            dial = onDemandDial
        } else {
            let current = generation
            dial = Task { await self.dialOnDemand(current) }
            onDemandDial = dial
        }
        return await dial.value
    }

    private func dialOnDemand(_ current: Int) async -> (any IrohLink)? {
        let asked = clock.now
        var connected: (any IrohLink)?
        if known() != nil { connected = await connectOnce(for: current, timeout: attemptTimeouts.first, lookingUp: false) }
        if connected == nil, generation == current, !shut { connected = await connectOnce(for: current) }
        onDemandDial = nil
        guard generation == current, !shut else {
            await connected?.close()
            return running ? await readyLink() : nil
        }
        connectingNow = false
        guard let connected else {
            resolveWaiters(nil)
            if running { keepConnected() }
            return nil
        }
        linger?.cancel()
        linger = nil
        link = connected
        lastHeard = clock.now
        currentRoute = connected.path().route
        if running {
            connectingNow = false
            adopt(connected)
            resolveWaiters(connected)
            keepConnected()
        } else {
            observer?(.connectedOnDemand(currentRoute, after: asked.duration(to: clock.now)))
        }
        return connected
    }

    /// A connection opened in the background closes once nothing has used it for a moment, so
    /// a request that follows another one reuses it.
    private func release() {
        inUse -= 1
        guard !running, inUse == 0 else { return }
        guard link != nil else { return finishLeaving() }
        linger?.cancel()
        let watched = link, wait = lingerAfterUse
        linger = Task {
            try? await Task.sleep(for: wait)
            guard !Task.isCancelled else { return }
            await self.closeUnused(watched)
        }
    }

    private func closeUnused(_ watched: (any IrohLink)?) async {
        guard !running, inUse == 0, let closing = link, closing === watched else { return }
        link = nil
        currentRoute = nil
        linger = nil
        endpointSlept = true
        observer?(.released)
        await closing.close()
        if inUse == 0 { finishLeaving() }
    }

    private func expire(_ id: UUID) {
        waiters.removeValue(forKey: id)?.resume(returning: nil)
    }

    private func resolveWaiters(_ link: (any IrohLink)?) {
        let pending = waiters
        waiters.removeAll()
        for continuation in pending.values { continuation.resume(returning: link) }
    }

    private func drop(_ dropped: any IrohLink) {
        guard let link, link === dropped else { return }
        self.link = nil
        currentRoute = nil
        if running {
            wasLost = true
            observer?(.lost)
        } else {
            observer?(.released)
        }
        Task { await dropped.close() }
        if running { keepConnected() }
    }

    private func keepConnected() {
        keeper?.cancel()
        generation += 1
        connectingNow = liveLink == nil
        let current = generation
        keeper = Task { await self.connectLoop(current) }
    }

    private func connectLoop(_ current: Int) async {
        defer {
            if generation == current {
                connectingNow = false
                keeper = nil
            }
        }
        var failures = 0
        while running || inUse > 0, generation == current, !shut, !Task.isCancelled {
            if liveLink == nil {
                connectingNow = true
                if failures >= rebindAfterFailures, failures % rebindAfterFailures == 0, endpointDialed {
                    renewEndpoint()
                }
                let connected = await connectOnce(for: current, timeout: attemptTimeouts.indices.contains(failures) ? attemptTimeouts[failures] : nil,
                                                  lookingUp: !failures.isMultiple(of: 2))
                guard running || inUse > 0, generation == current, !shut else {
                    if generation == current {
                        connectingNow = false
                        keeper = nil
                    }
                    await connected?.close()
                    return
                }
                connectingNow = false
                resolveWaiters(connected)
                guard let connected else {
                    guard running else { return }
                    let delay = retryDelays[min(failures, retryDelays.count - 1)]
                    failures += 1
                    try? await Task.sleep(for: delay)
                    continue
                }
                failures = 0
                adopt(connected)
            }
            guard running else { return }
            guard let watched = link else { continue }
            for await path in watched.pathChanges() {
                guard link === watched, let route = path.route, route != currentRoute else { continue }
                currentRoute = route
                observer?(.routeChanged(route))
            }
            guard generation == current else { return }
            if link === watched {
                link = nil
                currentRoute = nil
                wasLost = true
                observer?(.lost)
            }
        }
    }

    private func adopt(_ connected: any IrohLink) {
        link = connected
        lastHeard = clock.now
        currentRoute = connected.path().route
        if wasLost {
            wasLost = false
            observer?(.recovered(currentRoute))
        }
        if let startedAt {
            observer?(.connected(currentRoute, after: startedAt.duration(to: clock.now)))
            self.startedAt = nil
        }
    }

    /// A dial that has not answered in a few seconds is stuck more often than slow: the ones that
    /// worked on mobile data answered in under two, so the first attempts give up early.
    /// One that is given up on, or replaced by a newer one, ends there with its endpoint, so it can
    /// never connect later beside the one that took its place.
    private func connectOnce(for current: Int, timeout: Duration? = nil, lookingUp: Bool = true) async -> (any IrohLink)? {
        let timed = UUID(), started = now()
        enter(.findMac, timed)
        let result = await attemptOnce(for: current, timed: timed, timeout: min(timeout ?? dialTimeout, dialTimeout), lookingUp: lookingUp)
        enter(nil, timed)
        let spans = attemptSpans.removeValue(forKey: timed) ?? []
        let link = try? result.get()
        var failure: IrohAttempt.Failure?
        if case .failure(let why) = result { failure = generation == current && !shut ? why : .replaced }
        attemptObserver?(IrohAttempt(failure: failure, route: link?.path().route, duration: started.duration(to: now()), spans: spans))
        return link
    }

    private func attemptOnce(for current: Int, timed: UUID, timeout: Duration, lookingUp: Bool) async -> Result<any IrohLink, IrohAttempt.Failure> {
        guard let mac = await target(lookingUp: lookingUp, within: timeout), let macEndpoint = IrohIdentity.endpointBytes(mac.endpointID),
              let hello = try? IrohHello.message(macID: macID, deviceID: deviceID, deviceEndpoint: dialer.endpointID,
                                                 macEndpoint: macEndpoint, signing: signing)
        else { return .failure(.macNotFound) }
        guard generation == current, !shut else { return .failure(.replaced) }
        let id = beginAttempt()
        defer { if attempt == id { attempt = nil } }
        let dialer = dialer
        enter(.dial, timed)
        let link: any IrohLink
        do { link = try await Deadline.run(within: timeout) { try await dialer.dial(mac) } }
        catch {
            if attempt == id, error is DeadlineExceeded || error is CancellationError { renewEndpoint() }
            return .failure(error is DeadlineExceeded ? .dialTimeout : .dialFailed)
        }
        enter(.hello, timed)
        let failure: IrohAttempt.Failure
        do {
            let reply = try await RequestTrace.$current.withValue(nil) {
                try await Deadline.run(within: timeout) {
                    try await link.exchange(hello, answerLimit: 4096)
                }
            }
            if IrohHello.accepted(reply) { return .success(link) }
            failure = .helloRefused
        } catch { failure = error is DeadlineExceeded ? .helloTimeout : .helloFailed }
        await link.close()
        return .failure(failure)
    }

    /// Every other attempt looks the Mac up again: what is known may be old, and at home the lookup
    /// may never answer, so it only gets the time of one attempt.
    private func target(lookingUp: Bool, within timeout: Duration) async -> IrohMacAddress? {
        guard known() != nil else { return await lookedUp() }
        guard lookingUp else { return known() }
        let found = try? await Deadline.run(within: timeout) { await self.lookedUp() }
        return found ?? known()
    }

    private func lookedUp() async -> IrohMacAddress? {
        guard let mac = await address() else { return nil }
        guard mac.relay != nil, prepared != mac else { return mac }
        do { try await prepare(mac) } catch { return nil }
        prepared = mac
        return mac
    }

    private func beginAttempt() -> UUID {
        if attempt != nil || endpointSlept { renewEndpoint() }
        endpointSlept = false
        let id = UUID()
        attempt = id
        endpointDialed = true
        return id
    }

    private func renewEndpoint() {
        attempt = nil
        endpointDialed = false
        guard !shut else { return }
        dialer.renew()
    }
}
