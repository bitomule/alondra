// implements: app-resend
// implements: phone-connection
// implements: phone-connection/launch
// implements: phone-connection/measurements
import AlondraTransport
import AlondraContract
import Foundation

public struct FeedSnapshot: Equatable, Sendable {
    public let documents: [String: ViewDocument]
    public let status: ViewStatus?
    public let cursor: String?
    public let dataEpoch: String?
    public let reset: Bool
}

public enum FeedEvent: Equatable, Sendable {
    case stale([String])
    case reset
    case snapshot(FeedSnapshot)
    /// Every open view is what the Mac has.
    case current(FeedConfirmation)
}

/// When the Mac last said every open view was current, and the version each one had.
public struct FeedConfirmation: Equatable, Sendable {
    public let at: Date
    public let versions: [String: String]

    public init(at: Date, versions: [String: String]) {
        self.at = at
        self.versions = versions
    }
}

public struct ViewLease: Hashable, Sendable {
    public let id: UUID
    public let key: String
    public init(id: UUID = UUID(), key: String) { self.id = id; self.key = key }
}

/// One actor instance belongs to one authenticated device identity. Open view keys are the
/// union of active screens in that identity; changing the union cancels and replaces its poll.
public actor FeedSession {
    private let transport: any ViewTransport
    public nonisolated let openings: ScreenOpenings
    private let client: ViewClient
    private let lang: String
    private var capabilities: [String] = []
    /// Whether the Mac was asked what it offers. No view is asked for before, since the answer to one
    /// that did not say what this app understands is asked for again.
    private enum Offer { case unknown, learning(UUID, Task<Void, Never>), known }
    private var offer: Offer
    private var lastOffered: [String]?
    /// What this device keeps of the screens it opened; nil where nothing is kept.
    private let saved: SavedScreens?
    /// The Mac answered this session, so the epoch held is the Mac's and not only a saved one.
    private var heardFromMac = false
    /// When the Mac last sent or confirmed what this session holds.
    private var confirmedAt: Date?
    private static let implementedCapabilities: Set<String> = ["account_presentation", "model_selection", "probata_map", "provider_accounts", "spec_fields"]
    private var leases: [UUID: String] = [:]
    private var versions: [String: String] = [:]
    private var documents: [String: ViewDocument] = [:]
    /// The cards a view brought inside it, by that view's key, kept so a screen opening one draws it
    /// at once; a card a screen holds open is that screen's to keep current.
    private var embedded: [String: Set<String>] = [:]
    /// The last views whose screens closed, the latest at the end. The poll keeps naming them, so a
    /// screen that comes back unchanged is shown as it was; one the Mac names as changed is forgotten.
    private var closed: [String] = []
    private static let closedLimit = 8
    /// The most views the Mac takes in one poll.
    private static let pollLimit = 16
    /// The views the last poll named, for as long as what this device holds of them is what it named.
    private var polled: Set<String> = []
    /// The views being read from this device, which the poll leaves to that read.
    private var bringing: Set<String> = []
    private enum LoadError: Error, Sendable { case epochMismatch }
    struct LoadKey: Hashable, Sendable {
        let key: String
        let known: String?
    }
    private struct LoadCompletion: Sendable {
        let owner: UUID
        let lifetime: UUID
        let result: Result<ViewFetch, any Error>
        let epochGeneration: UInt64
        let retired: Bool
        let leaseIDs: Set<UUID>

        init(owner: UUID, lifetime: UUID, result: Result<ViewFetch, any Error>, epochGeneration: UInt64, retired: Bool = false, leaseIDs: Set<UUID> = []) {
            self.owner = owner; self.lifetime = lifetime; self.result = result
            self.epochGeneration = epochGeneration; self.retired = retired; self.leaseIDs = leaseIDs
        }
    }
    public enum LoadPriority: Sendable { case interactive, background }
    private struct LoadWaiter {
        let priority: LoadPriority
        let continuation: CheckedContinuation<LoadCompletion, Never>
    }
    private struct InFlightLoad {
        let id: UUID
        var lifetime: UUID
        var epochGeneration: UInt64
        var capabilities: [String]
        let requiredEpoch: String?
        var priority: LoadPriority
        var task: Task<Void, Never>?
        var waiters: [UUID: LoadWaiter]
    }
    private var inFlightLoads: [LoadKey: InFlightLoad] = [:]
    private static let loadLimit = 4
    private static let backgroundLimit = loadLimit - 1
    private var runningPriorities: [UUID: LoadPriority] = [:]
    private var interactiveAdmissions = 0
    private(set) var runningLoadTasks: [UUID: Task<Void, Never>] = [:]
    var runningLoadIDs: Set<UUID> { Set(runningLoadTasks.keys) }
    private var pendingLoads: [(request: LoadKey, id: UUID)] = []
    private(set) var loadOwners: [String: UUID] = [:]
    private(set) var loadLifetimes: [String: UUID] = [:]
    private var cursorLoadOwner: UUID?
    private var feedOwnsCursor = false
    private var epochGeneration: UInt64 = 0
    private var cursor: String?
    private var dataEpoch: String?
    private var status: ViewStatus?
    private var reset = false
    private var active = true
    private(set) var generation: UInt64 = 0
    private var feedTask: Task<Void, Never>?
    private var opening = 0
    /// A view asked for a poll while others were still opening.
    private var restartOwed = false
    /// The open views whose current version this app cannot read: kept out of the poll, which would
    /// name them as changed without end, until the connection is retried or they open again.
    private var unreadable: Set<String> = []
    private var probeTask: Task<Void, Never>?
    /// The app is in the background: nothing is asked on this session's own account until `wake()`.
    private var resting = false
    private var probeOwed = false
    /// The Mac may hold changes this device has not heard of: the next poll is answered at once.
    private var behind = false
    private var askingAtOnce = false
    private var behindSince = ContinuousClock.now
    /// When the Mac last answered a read of each open view. One it answered since this device fell
    /// behind is read again only when the Mac names it as changed.
    private var answeredAt: [String: ContinuousClock.Instant] = [:]
    private struct Reading {
        let id: UUID
        var task: Task<Void, any Error>?
    }
    /// The open views being read for the poll. They outlive it: asking again what changed, as every
    /// screen that opens does, does not cut them.
    private var readings: [String: Reading] = [:]
    private struct AskedAhead {
        /// Nil when the request was cut before its answer.
        let mark: String?
        var answeredAt: Date?
        /// The Mac did not bring it: it is asked for again once the connection is retried.
        var failed = false
    }
    /// The rows in sight of each list on screen.
    private var inSight: [String: [ScreenInSight]] = [:]
    private var askedAhead: [String: AskedAhead] = [:]
    /// The keys asked for in advance, the latest at the end.
    private var aheadOrder: [String] = []
    private(set) var askingAhead: [String: Task<Void, Never>] = [:]
    private static let aheadAtOnce = 2
    private static let aheadKept = 24
    private let mayAskAhead: @Sendable () -> Bool
    /// The last poll was refused for what this app announces, and no poll was answered since.
    private var announcementRefused = false
    /// The last poll got no answer, so what this device holds may be older than what the Mac has.
    private var unanswered = false
    private var subscribers: [UUID: AsyncStream<FeedSnapshot>.Continuation] = [:]
    private var eventSubscribers: [UUID: AsyncStream<FeedEvent>.Continuation] = [:]
    private var reconnectionSubscribers: [UUID: AsyncStream<Void>.Continuation] = [:]
    private let retryDelay: @Sendable (Int) async throws -> Void
    private let restartCoalescing: Duration
    private let now: @Sendable () -> Date
    private let reconcileActions: (@Sendable (String, @escaping @Sendable () async -> Bool) async -> Void)?
    private var recoveryTask: Task<Void, Never>?
    private var recoveryID: UUID?
    private var recoveryWanted: (generation: UInt64, epoch: String)?
    private var recoveryGeneration: UInt64 = 0
    private var recoveredGeneration: UInt64?
    private var recoveredEpoch: String?

    public init(transport: any ViewTransport, client: ViewClient, lang: String, openings: ScreenOpenings = ScreenOpenings(),
                saved: SavedScreens? = nil, asksOfferFirst: Bool = false, mayAskAhead: @escaping @Sendable () -> Bool = { false },
                retryDelay: @escaping @Sendable (Int) async throws -> Void = FeedSession.probePause,
                restartCoalescing: Duration = .milliseconds(150),
                now: @escaping @Sendable () -> Date = { Date() },
                reconcileActions: (@Sendable (String, @escaping @Sendable () async -> Bool) async -> Void)? = nil) {
        self.transport = transport; self.client = client; self.lang = lang; self.retryDelay = retryDelay
        self.openings = openings
        self.saved = saved
        self.mayAskAhead = mayAskAhead
        offer = asksOfferFirst ? .unknown : .known
        self.restartCoalescing = restartCoalescing
        self.now = now
        self.reconcileActions = reconcileActions
    }

    /// The poll is what notices that a Mac answers again, so after a failure it asks again at the
    /// same pace however long the Mac has been away; everything else waits for what it notices.
    public static func probePause(_: Int) async throws {
        try await Task.sleep(for: .seconds(5))
    }

    public func snapshots() -> AsyncStream<FeedSnapshot> {
        let id = UUID()
        let (stream, continuation) = AsyncStream<FeedSnapshot>.makeStream(bufferingPolicy: .bufferingNewest(1))
        guard active else { continuation.finish(); return stream }
        subscribers[id] = continuation
        continuation.yield(snapshot)
        continuation.onTermination = { [weak self] _ in Task { await self?.removeSubscriber(id) } }
        startFeedIfStopped()
        return stream
    }

    public func events() -> AsyncStream<FeedEvent> {
        let id = UUID()
        let (stream, continuation) = AsyncStream<FeedEvent>.makeStream(bufferingPolicy: .bufferingNewest(16))
        guard active else { continuation.finish(); return stream }
        eventSubscribers[id] = continuation
        continuation.yield(.snapshot(snapshot))
        continuation.onTermination = { [weak self] _ in Task { await self?.removeEventSubscriber(id) } }
        startFeedIfStopped()
        return stream
    }

    public func load(_ key: String, known: String?, priority: LoadPriority) async throws -> ViewFetch {
        try await ViewLoadContext.$priority.withValue(priority) { try await self.load(key, known: known) }
    }

    public func load(_ key: String, known: String? = nil) async throws -> ViewFetch {
        guard active else { throw CancellationError() }
        guard Self.validViewKey(key) else { throw FeedError.invalidKey }
        var request = LoadKey(key: key, known: known)
        var requiredEpoch: String?
        while true {
            let completion = try await waitForLoad(request, requiredEpoch: requiredEpoch)
            self.preconditionIsolated()
            try Task.checkCancellation()
            guard active else { throw CancellationError() }
            if case let .failure(error) = completion.result, error is CancellationError { throw error }
            var ownsLiveLease = completion.leaseIDs.isEmpty
            for id in completion.leaseIDs {
                if leases[id] == key { ownsLiveLease = true; break }
            }
            guard ownsLiveLease else { throw CancellationError() }
            if completion.epochGeneration != epochGeneration {
                if let document = documents[key], document.dataEpoch == dataEpoch { return .document(document) }
                request = LoadKey(key: key, known: nil)
                requiredEpoch = dataEpoch
                continue
            }
            // A terminal one-off result owns its bytes without retaining the key forever.
            if completion.retired {
                if let document = documents[key] {
                    return known == document.version ? .unchanged(cursor: cursor ?? document.cursor) : .document(document)
                }
                if let current = currentLoad(key) { request = current; continue }
                return try completion.result.get()
            }
            if loadLifetimes[key] != completion.lifetime {
                guard openKeys.contains(key) else { throw CancellationError() }
                if let document = documents[key] { return .document(document) }
                request = LoadKey(key: key, known: nil)
                continue
            }
            if loadOwners[key] != completion.owner {
                if let document = documents[key] {
                    return known == document.version ? .unchanged(cursor: cursor ?? document.cursor) : .document(document)
                }
                guard let current = currentLoad(key) else { throw CancellationError() }
                request = current
                continue
            }
            switch try completion.result.get() {
            case .document:
                guard let document = documents[key] else { throw CancellationError() }
                return .document(document)
            case let .unchanged(newCursor):
                guard let document = documents[key] else { throw FeedError.unexpectedUnchanged }
                return known == document.version ? .unchanged(cursor: newCursor) : .document(document)
            }
        }
    }

    private func waitForLoad(_ request: LoadKey, requiredEpoch: String?) async throws -> LoadCompletion {
        let priority = ViewLoadContext.priority
        let waiter = UUID()
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return await withCheckedContinuation { continuation in
                if Task.isCancelled {
                    continuation.resume(returning: LoadCompletion(owner: UUID(), lifetime: UUID(), result: .failure(CancellationError()), epochGeneration: epochGeneration))
                } else if var load = inFlightLoads[request] {
                    load.waiters[waiter] = LoadWaiter(priority: priority, continuation: continuation)
                    if priority == .interactive {
                        load.priority = .interactive
                    }
                    inFlightLoads[request] = load
                    admitLoads()
                } else {
                    startLoad(request, waiters: [waiter: LoadWaiter(priority: priority, continuation: continuation)], requiredEpoch: requiredEpoch)
                }
            }
        } onCancel: {
            Task { await self.cancelLoadWaiter(waiter) }
        }
    }

    private static func priority(of waiters: [UUID: LoadWaiter]) -> LoadPriority {
        for waiter in waiters.values where waiter.priority == .interactive { return .interactive }
        return .background
    }

    private func startLoad(_ request: LoadKey, waiters: [UUID: LoadWaiter], requiredEpoch: String? = nil) {
        let id = UUID()
        let lifetime = loadLifetimes[request.key] ?? UUID()
        loadLifetimes[request.key] = lifetime
        loadOwners[request.key] = id
        cursorLoadOwner = id
        inFlightLoads[request] = InFlightLoad(id: id, lifetime: lifetime, epochGeneration: epochGeneration, capabilities: capabilities, requiredEpoch: requiredEpoch, priority: Self.priority(of: waiters), task: nil, waiters: waiters)
        pendingLoads.append((request, id))
        admitLoads()
    }

    private func admitLoads() {
        guard active else { return }
        guard case .known = offer else {
            if !pendingLoads.isEmpty { learnOffer() }
            return
        }
        var live: [(request: LoadKey, id: UUID)] = []
        for pending in pendingLoads where inFlightLoads[pending.request]?.id == pending.id { live.append(pending) }
        pendingLoads = live
        while runningLoadTasks.count < Self.loadLimit, !pendingLoads.isEmpty {
            var interactive: Int?
            var background: Int?
            var runningBackground = 0
            for priority in runningPriorities.values where priority == .background { runningBackground += 1 }
            let backgroundAvailable = runningBackground < Self.backgroundLimit
            for index in pendingLoads.indices {
                let priority = inFlightLoads[pendingLoads[index].request]?.priority
                if interactive == nil, priority == .interactive { interactive = index }
                if background == nil, backgroundAvailable, priority == .background { background = index }
            }
            let index: Int
            if let background, interactive == nil || interactiveAdmissions >= 3 {
                index = background
                interactiveAdmissions = 0
            } else if let interactive {
                index = interactive
                interactiveAdmissions = min(3, interactiveAdmissions + 1)
            } else { break }
            let next = pendingLoads.remove(at: index)
            guard var load = inFlightLoads[next.request], load.id == next.id else { continue }
            let transport = self.transport
            let client = self.client
            let lang = self.lang
            let capabilities = load.capabilities
            let trace = RequestTrace(now: openings.now)
            let task = Task { @concurrent [weak self] in
                let result: Result<ViewFetch, any Error>
                do {
                    try Task.checkCancellation()
                    let fetched = try await RequestTrace.$current.withValue(trace) {
                        try await transport.fetchView(key: next.request.key, client: client, lang: lang, known: next.request.known, capabilities: capabilities)
                    }
                    try Task.checkCancellation()
                    result = .success(fetched)
                } catch { result = .failure(error) }
                await self?.finishLoad(next.request, id: next.id, result: result, trace: trace)
            }
            load.task = task
            runningLoadTasks[next.id] = task
            runningPriorities[next.id] = load.priority
            inFlightLoads[next.request] = load
        }
    }

    private func finishLoad(_ request: LoadKey, id: UUID, result: Result<ViewFetch, any Error>, trace: RequestTrace) {
        let owned = loadOwners[request.key] == id
        let shown = documents[request.key]
        completeLoad(request, id: id, result: result)
        if owned {
            // Learning what the Mac offers drops the first answer and asks again, so only one that was kept is content.
            let held = documents[request.key]
            let kept = if case let .success(.document(document)) = result { held?.version == document.version } else { false }
            let unchanged = if case .success(.unchanged) = result { held != nil && held?.savedAt == nil } else { false }
            openings.read(request.key, trace, brought: kept, current: kept || unchanged,
                          redraws: held?.version != shown?.version || held?.dataEpoch != shown?.dataEpoch || held?.savedAt != shown?.savedAt)
        }
        runningLoadTasks.removeValue(forKey: id)
        runningPriorities.removeValue(forKey: id)
        admitLoads()
        askAhead()
    }

    private func currentLoad(_ key: String) -> LoadKey? {
        inFlightLoads.first { $0.key.key == key && $0.value.id == loadOwners[key] }?.key
    }

    func completeLoad(_ request: LoadKey, id: UUID, result: Result<ViewFetch, any Error>) {
        guard let load = inFlightLoads[request], load.id == id else { return }
        guard load.capabilities == capabilities else { recoverUnconditional(request.key); return }
        if loadOwners[request.key] == id, case let .success(.document(document)) = result,
           updateCapabilities(from: document.service) { return }
        guard loadOwners[request.key] == id else {
            inFlightLoads.removeValue(forKey: request)
            pendingLoads.removeAll { $0.id == load.id }
            if let current = currentLoad(request.key), var owner = inFlightLoads[current] {
                owner.waiters.merge(load.waiters) { existing, _ in existing }
                if Self.priority(of: owner.waiters) == .interactive {
                    owner.priority = .interactive
                }
                inFlightLoads[current] = owner
                admitLoads()
            } else {
                let cancelled = LoadCompletion(owner: load.id, lifetime: load.lifetime, result: .failure(CancellationError()), epochGeneration: load.epochGeneration)
                for waiter in load.waiters.values { waiter.continuation.resume(returning: cancelled) }
                pruneLoadMetadata(request.key)
            }
            return
        }
        var accepted = result
        var changedEpoch = false
        switch result {
        case let .success(.document(document)):
            if let required = load.requiredEpoch, document.dataEpoch != required {
                accepted = .failure(LoadError.epochMismatch)
            } else if document.dataEpoch != dataEpoch {
                if dataEpoch == nil || (cursorLoadOwner == id && load.epochGeneration == epochGeneration && load.requiredEpoch == nil) {
                    changedEpoch = dataEpoch != nil
                    dataEpoch = document.dataEpoch
                    cursor = document.cursor
                    status = document.status
                    feedOwnsCursor = false
                    epochGeneration &+= 1
                    forgetViews()
                    resetLoads(preserving: request)
                    if changedEpoch { emit(.reset) }
                } else {
                    recoverUnconditional(request.key)
                    return
                }
            }
            if case .success = accepted {
                heardFromMac = true
                if openKeys.contains(request.key) { answeredAt[request.key] = .now }
                confirmedAt = now()
                if Self.isTransientPicker(request.key) && !openKeys.contains(request.key) {
                    documents[request.key] = nil
                    versions[request.key] = nil
                } else {
                    documents[request.key] = document
                    unreadable.remove(request.key)
                    if openKeys.contains(request.key) { saved?.keep(document, at: now()) }
                    versions[request.key] = document.version
                    keepEmbedded(document.firstCards.filter { $0.dataEpoch == document.dataEpoch }, from: request.key)
                }
                if !feedOwnsCursor, cursorLoadOwner == id || cursor == nil {
                    cursor = document.cursor
                }
                publish(reset: changedEpoch)
                scheduleRecovery()
            }
        case let .success(.unchanged(newCursor)):
            if let document = documents[request.key], request.known == document.version,
               document.dataEpoch == dataEpoch {
                heardFromMac = true
                if openKeys.contains(request.key) { answeredAt[request.key] = .now }
                confirm([request.key])
                if !feedOwnsCursor, cursorLoadOwner == id { cursor = newCursor }
                publish(reset: false)
            } else if request.known != nil {
                recoverUnconditional(request.key)
                return
            } else {
                accepted = .failure(FeedError.unexpectedUnchanged)
            }
        case let .failure(error):
            if Self.isMissingView(error) {
                saved?.forget(request.key)
                if versions.removeValue(forKey: request.key) != nil {
                    documents.removeValue(forKey: request.key)
                    emit(.stale([request.key]))
                    publish(reset: false)
                }
                accepted = .failure(FeedError.missingView)
            }
        }
        guard let current = inFlightLoads[request], current.id == id else { return }
        let matching = inFlightLoads.keys.filter { $0.key == request.key }
        var waiters: [UUID: LoadWaiter] = [:]
        for key in matching {
            guard let finished = inFlightLoads.removeValue(forKey: key) else { continue }
            pendingLoads.removeAll { $0.id == finished.id }
            if finished.id != id { finished.task?.cancel() }
            waiters.merge(finished.waiters) { existing, _ in existing }
        }
        let retired = pruneLoadMetadata(request.key)
        let completion = LoadCompletion(owner: id, lifetime: current.lifetime, result: accepted, epochGeneration: epochGeneration, retired: retired,
            leaseIDs: Set(leases.filter { $0.value == request.key }.keys))
        for waiter in waiters.values { waiter.continuation.resume(returning: completion) }
    }

    private func recoverUnconditional(_ key: String) {
        // An older unconditional request can still describe the cache rejected by the newer answer.
        let requests = inFlightLoads.keys.filter { $0.key == key }
        var waiters: [UUID: LoadWaiter] = [:]
        for request in requests {
            guard let load = inFlightLoads.removeValue(forKey: request) else { continue }
            pendingLoads.removeAll { $0.id == load.id }
            waiters.merge(load.waiters) { existing, _ in existing }
            load.task?.cancel()
        }
        guard !waiters.isEmpty else { pruneLoadMetadata(key); return }
        startLoad(LoadKey(key: key, known: nil), waiters: waiters, requiredEpoch: dataEpoch)
    }

    @discardableResult
    private func pruneLoadMetadata(_ key: String) -> Bool {
        guard documents[key] == nil, !openKeys.contains(key),
              !inFlightLoads.contains(where: { $0.key.key == key }) else { return false }
        let owner = loadOwners.removeValue(forKey: key)
        loadLifetimes.removeValue(forKey: key)
        if cursorLoadOwner == owner { cursorLoadOwner = nil }
        return true
    }

    private func cancelLoadWaiter(_ id: UUID) {
        guard let request = inFlightLoads.first(where: { $0.value.waiters[id] != nil })?.key,
              var load = inFlightLoads[request], let waiter = load.waiters.removeValue(forKey: id) else { return }
        if load.task == nil {
            load.priority = Self.priority(of: load.waiters)
        }
        inFlightLoads[request] = load
        waiter.continuation.resume(returning: LoadCompletion(owner: load.id, lifetime: load.lifetime, result: .failure(CancellationError()), epochGeneration: load.epochGeneration))
        let needed = inFlightLoads.contains { $0.key.key == request.key && !$0.value.waiters.isEmpty }
        if !needed {
            cancelLoads(request.key)
        } else if load.waiters.isEmpty, loadOwners[request.key] != load.id {
            inFlightLoads.removeValue(forKey: request)?.task?.cancel()
            pendingLoads.removeAll { $0.id == load.id }
        }
    }

    private func cancelLoads(_ key: String) {
        let requests = inFlightLoads.keys.filter { $0.key == key }
        loadOwners.removeValue(forKey: key)
        loadLifetimes.removeValue(forKey: key)
        for request in requests {
            guard let load = inFlightLoads.removeValue(forKey: request) else { continue }
            pendingLoads.removeAll { $0.id == load.id }
            load.task?.cancel()
            let cancelled = LoadCompletion(owner: load.id, lifetime: load.lifetime, result: .failure(CancellationError()), epochGeneration: load.epochGeneration)
            for waiter in load.waiters.values { waiter.continuation.resume(returning: cancelled) }
        }
    }

    private func resetLoads(preserving preservedRequest: LoadKey? = nil) {
        var preserved = preservedRequest.flatMap { inFlightLoads[$0] }
        var waiters: [String: [UUID: LoadWaiter]] = [:]
        for (request, load) in inFlightLoads {
            if load.id == preserved?.id { continue }
            load.task?.cancel()
            if request.key == preservedRequest?.key {
                preserved?.waiters.merge(load.waiters) { existing, _ in existing }
            } else {
                waiters[request.key, default: [:]].merge(load.waiters) { existing, _ in existing }
            }
        }
        inFlightLoads.removeAll()
        pendingLoads.removeAll()
        loadOwners.removeAll(); loadLifetimes.removeAll()
        for key in openKeys { loadLifetimes[key] = UUID() }
        if let preservedRequest, var load = preserved {
            load.lifetime = UUID(); load.epochGeneration = epochGeneration
            loadLifetimes[preservedRequest.key] = load.lifetime
            loadOwners[preservedRequest.key] = load.id
            inFlightLoads[preservedRequest] = load
        }
        for (key, waiting) in waiters where !waiting.isEmpty {
            startLoad(LoadKey(key: key, known: nil), waiters: waiting, requiredEpoch: dataEpoch)
        }
    }

    public func fetchContent(_ content: ContentRef) async throws -> String {
        guard active else { throw CancellationError() }
        return try await transport.fetchContent(content)
    }

    public func fetchAttachment(_ attachment: Attachment) async throws -> Data {
        guard active else { throw CancellationError() }
        return try await transport.fetchAttachment(attachment)
    }

    public func downloadAttachment(_ attachment: Attachment, to file: URL,
                                   progress: @escaping @Sendable (UInt64, UInt64) -> Void) async throws {
        guard active else { throw CancellationError() }
        try await transport.downloadAttachment(attachment, to: file, progress: progress)
    }

    @discardableResult
    public func open(_ key: String) async throws -> (lease: ViewLease, document: ViewDocument?) {
        guard active else { throw CancellationError() }
        guard Self.validViewKey(key) else { throw FeedError.invalidKey }
        let lease = ViewLease(key: key)
        let wasOpen = openKeys.contains(key)
        leases[lease.id] = key
        if let position = closed.firstIndex(of: key) { comeBack(to: closed.remove(at: position)) }
        forgetOldestClosed()
        if let saved, documents[key] == nil {
            bringing.insert(key)
            await bring(key, from: saved)
            bringing.remove(key)
            guard active, leases[lease.id] != nil else { throw CancellationError() }
        }
        if !wasOpen, behind, documents[key]?.savedAt == nil, let asked = askedAhead[key] {
            documents[key]?.savedAt = asked.answeredAt ?? confirmedAt ?? now()
        }
        // It may have come inside another view, which is all this device had kept of it.
        if let cached = documents[key] { saved?.keep(cached, at: cached.savedAt ?? confirmedAt ?? now()) }
        saved?.opened(key)
        if let cached = documents[key] {
            if !wasOpen, !(isFollowed(key) && polled.contains(key)) { restartFeedWhenOpensSettle() }
            return (lease, cached)
        }
        opening += 1
        var settled = false
        func settle() { if !settled { settled = true; opening -= 1 } }
        do {
            let result = try await load(key)
            settle()
            guard active, leases[lease.id] != nil else { throw CancellationError() }
            guard case let .document(document) = result else { throw FeedError.unexpectedUnchanged }
            if !wasOpen || feedTask == nil { restartFeedWhenOpensSettle() }
            return (lease, document)
        } catch FeedError.missingView {
            settle()
            guard active, leases[lease.id] != nil else { throw CancellationError() }
            if !wasOpen || feedTask == nil { restartFeedWhenOpensSettle() }
            return (lease, nil)
        } catch {
            settle()
            close(lease)
            if restartOwed { restartFeedWhenOpensSettle() }
            if !(error is CancellationError), Self.isTransient(error) { probeUntilAnswered() }
            throw error
        }
    }

    /// Views opening one after another send one poll for all of them: only the last one to finish
    /// loading restarts it, instead of each cutting the poll the one before it started.
    private func restartFeedWhenOpensSettle() {
        restartOwed = opening > 0
        if !restartOwed { restartFeed() }
    }

    /// Puts what this device kept of `key` in place, for the poll to confirm it or name it as changed.
    private func bring(_ key: String, from saved: SavedScreens) async {
        let start = openings.now()
        guard let document = await saved.screen(key), active, documents[key] == nil,
              dataEpoch == nil || dataEpoch == document.dataEpoch else { return }
        if dataEpoch == nil {
            dataEpoch = document.dataEpoch
            status = document.status
        }
        documents[key] = document
        versions[key] = document.version
        keepEmbedded(document.firstCards(savedAt: document.savedAt), from: key)
        behind = true
        openings.readSaved(ViewKey(rawValue: key), since: start)
    }

    /// The Mac said these views, and the cards that came inside them, are what this device shows.
    /// Returns whether any of them was only a saved one until now.
    @discardableResult
    private func confirm(_ keys: Set<String>) -> Bool {
        let unconfirmed = keys.union(keys.flatMap { embedded[$0] ?? [] }).filter { documents[$0]?.savedAt != nil }
        for key in unconfirmed { documents[key]?.savedAt = nil }
        confirmedAt = now()
        saved?.confirm(versions.filter { keys.contains($0.key) }, at: now())
        return !unconfirmed.isEmpty
    }

    private func announceConfirmed(except stale: [String] = []) {
        emit(.current(FeedConfirmation(at: now(), versions: versions.filter { documents[$0.key]?.savedAt == nil && !stale.contains($0.key) })))
    }

    private func keepEmbedded(_ cards: [ViewDocument], from key: String) {
        let cards = cards.filter { card in
            guard Self.validViewKey(card.key), card.key != key, !openKeys.contains(card.key) else { return false }
            guard card.savedAt != nil, let held = documents[card.key] else { return true }
            return held.savedAt != nil
        }
        let kept = Set(cards.map(\.key))
        let elsewhere = embedded.filter { $0.key != key }.values.reduce(into: Set<String>()) { $0.formUnion($1) }
        for gone in (embedded[key] ?? []).subtracting(kept).subtracting(elsewhere) where !followedKeys.contains(gone) {
            documents[gone] = nil; versions[gone] = nil
        }
        for card in cards {
            documents[card.key] = card; versions[card.key] = card.version
        }
        embedded[key] = kept.isEmpty ? nil : kept
    }

    public func close(_ lease: ViewLease) {
        guard leases.removeValue(forKey: lease.id) != nil else { return }
        guard !openKeys.contains(lease.key) else { return }
        let isBeingRead = inFlightLoads.keys.contains { $0.key == lease.key }
        readings[lease.key] = nil
        answeredAt[lease.key] = nil
        cancelLoads(lease.key)
        unreadable.remove(lease.key)
        if documents[lease.key] == nil || isBeingRead || Self.isTransientPicker(lease.key) {
            forget(lease.key)
        } else {
            closed.append(lease.key)
            forgetOldestClosed()
        }
        keepEmbedded([], from: lease.key)
        publish(reset: false)
        if followedKeys.isEmpty { restartFeed() }
    }

    private static func isTransientPicker(_ key: String) -> Bool {
        key == "issue_picker" || key.hasPrefix("issue_picker?")
    }

    /// The Mac answered the last time, and is being asked whether what this device holds of `key` changed.
    private func isFollowed(_ key: String) -> Bool {
        feedTask != nil && !unanswered && followedKeys.contains(key)
    }

    /// With the Mac not answering, what was kept is shown as what this device had saved, and a device
    /// that saves nothing asks for it.
    private func comeBack(to key: String) {
        guard let document = documents[key] else { return }
        if !isFollowed(key) {
            guard saved != nil else { return forget(key) }
            if document.savedAt == nil { documents[key]?.savedAt = confirmedAt ?? now() }
            behind = true
        }
        keepEmbedded(document.firstCards(savedAt: documents[key]?.savedAt), from: key)
    }

    private func forget(_ key: String) {
        versions[key] = nil; documents[key] = nil
        polled.remove(key)
        closed.removeAll { $0 == key }
    }

    private func forgetViews() {
        versions.removeAll(); documents.removeAll(); embedded.removeAll()
        closed.removeAll(); polled.removeAll()
    }

    private func forgetOldestClosed() {
        let room = max(0, min(Self.closedLimit, Self.pollLimit - openKeys.count))
        for key in closed.dropLast(room) {
            guard askedAhead[key] != nil else { forget(key); continue }
            closed.removeAll { $0 == key }
            polled.remove(key)
        }
    }

    public func stop() {
        active = false
        recoveryWanted = nil; recoveryTask?.cancel()
        cutReadings()
        inSight.removeAll(); askedAhead.removeAll(); aheadOrder.removeAll()
        for key in Set(inFlightLoads.keys.map(\.key)) { cancelLoads(key) }
        leases.removeAll(); forgetViews()
        loadOwners.removeAll(); loadLifetimes.removeAll()
        cursor = nil; dataEpoch = nil; status = nil
        generation &+= 1; feedTask?.cancel(); feedTask = nil
        probeTask?.cancel(); probeTask = nil
        if case .learning(_, let task) = offer { task.cancel() }
        for continuation in subscribers.values { continuation.finish() }
        subscribers.removeAll()
        for continuation in eventSubscribers.values { continuation.finish() }
        eventSubscribers.removeAll()
        for continuation in reconnectionSubscribers.values { continuation.finish() }
        reconnectionSubscribers.removeAll()
    }

    var reconnectionListeners: Int { reconnectionSubscribers.count }
    public var openViewKeys: [String] { openKeys.sorted() }
    public func currentSnapshot() -> FeedSnapshot { snapshot }
    func heldDocument(_ key: String) -> ViewDocument? { documents[key] }

    /// What this device holds of `key`, when the Mac would say so if it had changed.
    public func currentDocument(_ key: String) -> ViewDocument? {
        guard isFollowed(key), !inFlightLoads.keys.contains(where: { $0.key == key }),
              let document = documents[key], document.savedAt == nil else { return nil }
        return document
    }

    private var snapshot: FeedSnapshot {
        FeedSnapshot(documents: documents.filter { !closed.contains($0.key) && !isOnlyAhead($0.key) }, status: status, cursor: cursor, dataEpoch: dataEpoch, reset: reset)
    }

    private var openKeys: Set<String> { Set(leases.values) }
    private var followedKeys: Set<String> { openKeys.union(closed) }

    private func publish(reset: Bool) {
        self.reset = reset
        let value = snapshot
        for continuation in subscribers.values { continuation.yield(value) }
        for continuation in eventSubscribers.values { continuation.yield(.snapshot(value)) }
    }

    /// Yields each time the Mac answers the poll, and each time the connection is retried on
    /// purpose (back in the foreground, a new network, a push): what failed tries again then.
    public func reconnections() -> AsyncStream<Void> {
        let id = UUID()
        let (stream, continuation) = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
        guard active else { continuation.finish(); return stream }
        reconnectionSubscribers[id] = continuation
        continuation.onTermination = { [weak self] _ in Task { await self?.removeReconnectionSubscriber(id) } }
        return stream
    }

    private func removeReconnectionSubscriber(_ id: UUID) {
        reconnectionSubscribers.removeValue(forKey: id)
    }

    private func emit(_ event: FeedEvent) {
        for continuation in eventSubscribers.values { continuation.yield(event) }
    }

    private func removeSubscriber(_ id: UUID) {
        subscribers.removeValue(forKey: id)
        stopFeedIfUnobserved()
    }

    private func removeEventSubscriber(_ id: UUID) {
        eventSubscribers.removeValue(forKey: id)
        stopFeedIfUnobserved()
    }

    /// The app went to the background. The poll waiting on the Mac ends, so its connection can close;
    /// what the screens hold is kept, and what they are still reading finishes.
    public func rest() async {
        guard active, !resting else { return }
        resting = true
        fallBehind()
        cutReadings()
        for asking in askingAhead.values { asking.cancel() }
        probeOwed = probeTask != nil
        let ending = [feedTask, probeTask]
        generation &+= 1; feedTask = nil; probeTask = nil
        for task in ending { task?.cancel() }
        for task in ending { await task?.value }
    }

    /// The app is back: asks at once what changed meanwhile.
    public func wake() {
        guard active, resting else { return }
        resting = false
        restartFeed()
        if probeOwed { probeUntilAnswered() }
        probeOwed = false
    }

    private func stopFeedIfUnobserved() {
        if subscribers.isEmpty && eventSubscribers.isEmpty {
            generation &+= 1; feedTask?.cancel(); feedTask = nil
        }
    }

    /// Listening adds no view to the poll. Cutting it would drop the reads of what just changed, and
    /// a screen that listens again on every answer would keep the poll asking without end.
    private func startFeedIfStopped() {
        if feedTask == nil { restartFeed() }
    }

    private func restartFeed() {
        generation &+= 1; feedTask?.cancel(); feedTask = nil
        polled.removeAll()
        scheduleRecovery()
        guard active, !resting, !followedKeys.isEmpty, (!subscribers.isEmpty || !eventSubscribers.isEmpty) else { return }
        guard case .known = offer else { return learnOffer() }
        probeTask?.cancel(); probeTask = nil
        let currentGeneration = generation
        let coalescing = restartCoalescing
        feedTask = Task { [weak self] in
            // Views opening one after another each restart the poll: only the last one's is sent.
            if coalescing > .zero {
                try? await Task.sleep(for: coalescing)
                guard !Task.isCancelled else { return }
            }
            await self?.runFeed(generation: currentGeneration)
        }
    }

    /// With no view open there is no poll to notice that the Mac answers again, so what failed to
    /// open would wait for good: asks until it answers.
    private func probeUntilAnswered() {
        guard !resting else { probeOwed = true; return }
        guard active, feedTask == nil, probeTask == nil else { return }
        probeTask = Task { [weak self] in
            var failures = 1
            while !Task.isCancelled {
                guard let delay = self?.retryDelay else { return }
                do { try await delay(failures) } catch { return }
                guard await self?.probe() == false else { return }
                failures += 1
            }
        }
    }

    /// True once there is nothing left to ask.
    private func probe() async -> Bool {
        guard !Task.isCancelled else { return true }
        do {
            _ = try await transport.fetchChanges(client: client, lang: lang, wait: 0, cursor: cursor,
                                                 views: [], capabilities: capabilities)
        } catch {
            guard !Task.isCancelled, Self.isTransient(error) else { return true }
            return false
        }
        guard !Task.isCancelled else { return true }
        probeTask = nil
        announceReconnection()
        return true
    }

    private func runFeed(generation current: UInt64) async {
        defer { if generation == current { feedTask = nil } }
        var failures = 0
        while !Task.isCancelled, generation == current, !followedKeys.isEmpty,
              (!subscribers.isEmpty || !eventSubscribers.isEmpty) {
            do {
                let followedVersions = followedKeys.sorted().map { OpenViewVersion(key: $0, version: versions[$0] ?? "") }
                    .filter { !$0.version.isEmpty }
                let asked = Dictionary(uniqueKeysWithValues: followedVersions.map { ($0.key, $0.version) })
                polled = Set(asked.keys)
                let pollEpoch = epochGeneration
                // After a failure or a reconnection the Mac answers at once, so the app knows it is back
                // without waiting out a long poll; then the poll holds again until something changes.
                let atOnce = behind
                askingAtOnce = atOnce
                if atOnce { readWhatWasHeld(asked.keys.filter { openKeys.contains($0) }.sorted()) }
                defer { if generation == current { askingAtOnce = false } }
                let reply = try await transport.fetchChanges(client: client, lang: lang, wait: atOnce ? 0 : 50,
                                                             cursor: cursor, views: followedVersions, capabilities: capabilities)
                guard !Task.isCancelled, generation == current else { return }
                guard pollEpoch == epochGeneration else { continue }
                if updateCapabilities(from: reply.service) { return }
                if reply.superseded {
                    // Another poll of this device reached the Mac after this one: over the relay,
                    // usually one this session already cancelled. Ask again, slower each time, so two
                    // live pollers of one device cannot take turns as fast as they can.
                    failures += 1
                    do { try await retryDelay(failures) } catch { return }
                    continue
                }
                announceReconnection()
                heardFromMac = true
                unanswered = false
                let priorStatus = status
                let priorEpoch = dataEpoch
                feedOwnsCursor = true
                cursor = reply.cursor; dataEpoch = reply.dataEpoch; status = reply.status
                if reply.reset || priorEpoch != reply.dataEpoch {
                    epochGeneration &+= 1
                    forgetViews()
                    resetLoads()
                    emit(.reset)
                    publish(reset: true)
                    try await refresh(Array(openKeys).sorted(), generation: current)
                } else if !reply.stale.isEmpty {
                    // One read beside the question already has another version, and the next question names that one.
                    let changed = reply.stale.filter { versions[$0] == asked[$0] }
                    let keys = changed.filter { openKeys.contains($0) }.sorted()
                    for key in changed where closed.contains(key) { forget(key) }
                    // The rest are current even if one of these cannot be read.
                    if confirm(polled.subtracting(reply.stale)) { publish(reset: false); announceConfirmed(except: keys) }
                    if keys.isEmpty {
                        if priorStatus != reply.status { publish(reset: false) }
                    } else {
                        emit(.stale(keys))
                        try await refresh(keys, generation: current)
                    }
                } else if priorStatus != reply.status || priorEpoch != reply.dataEpoch {
                    publish(reset: false)
                }
                let missing = openKeys.filter { versions[$0] == nil && !unreadable.contains($0) && !bringing.contains($0) }.sorted()
                if !missing.isEmpty { try await refresh(missing, generation: current) }
                guard !Task.isCancelled, generation == current else { return }
                scheduleRecovery()
                failures = 0
                behind = false
                announcementRefused = false
                confirm(polled)
                announceConfirmed()
                askAhead()
            } catch is CancellationError { return }
            catch {
                // The cursor is kept, so the next poll resumes where this one stopped, or is
                // answered with a reset when the Mac's data changed meanwhile. Only a refusal
                // that retrying cannot fix ends the feed; reconnect() starts it again. Any route,
                // relay or network failure is retried, slower each time.
                guard !Task.isCancelled, generation == current else { return }
                if Self.isInvalidRequest(error), !capabilities.isEmpty, !announcementRefused {
                    announcementRefused = true
                    setCapabilities([])
                    return
                }
                unanswered = true
                guard Self.isTransient(error) else { return }
                if !behind { fallBehind() }
                failures += 1
                do { try await retryDelay(failures) } catch { return }
            }
        }
    }

    private func restartRecovery() {
        recoveryGeneration &+= 1
        recoveryWanted = nil; recoveryTask?.cancel()
    }

    private func scheduleRecovery() {
        guard active, heardFromMac, let epoch = dataEpoch, let reconcileActions else { return }
        guard recoveredGeneration != recoveryGeneration || recoveredEpoch != epoch else { return }
        if recoveryTask != nil {
            recoveryWanted = (recoveryGeneration, epoch)
            recoveryTask?.cancel()
            return
        }
        let id = UUID()
        let current = recoveryGeneration
        recoveredGeneration = current; recoveredEpoch = epoch
        recoveryID = id
        recoveryTask = Task { @concurrent [weak self] in
            await reconcileActions(epoch, { [weak self] in
                guard let self else { return false }
                return await self.recoveryIsCurrent(id, generation: current, epoch: epoch)
            })
            await self?.finishedRecovery(id)
        }
    }

    private func recoveryIsCurrent(_ id: UUID, generation current: UInt64, epoch: String) -> Bool {
        active && !Task.isCancelled && recoveryID == id && recoveryGeneration == current && dataEpoch == epoch
    }

    private func finishedRecovery(_ id: UUID) {
        guard recoveryID == id else { return }
        recoveryTask = nil; recoveryID = nil
        guard let wanted = recoveryWanted else { return }
        recoveryWanted = nil
        guard active, wanted.generation == recoveryGeneration, wanted.epoch == dataEpoch else { return }
        scheduleRecovery()
    }

    func drainRecovery() async {
        while let recoveryTask { await recoveryTask.value }
    }

    /// False only for a refusal from the Mac itself or a request no retry can fix.
    static func isTransient(_ error: any Error) -> Bool {
        func retryable(_ status: Int) -> Bool { status == 408 || status == 429 || status >= 500 }
        switch error {
        case let error as APIError:
            switch error {
            case .conflict, .unavailable, .inProgress: return true
            case let .outcomeUnknown(reason): return reason == nil
            case let .server(status, _, _, _), let .unexpected(status): return retryable(status)
            case .unauthorized, .forbidden: return false
            }
        case let error as FeedError:
            return error == .unexpectedUnchanged
        case is DirectSessionError, is AccountDeviceError, SealedRequestError.invalidRequest, SealedRequestError.operationIdentityConflict,
             RelayWireError.unauthorized, RelayWireError.invalidEndpoint, RelayWireError.invalidField,
             OperationError.invalidEndpoint:
            return false
        default:
            return true
        }
    }

    func refresh(_ keys: [String], generation current: UInt64) async throws {
        guard !Task.isCancelled, generation == current else { return }
        try await withThrowingTaskGroup(of: Void.self, isolation: self) { group in
            var remaining = keys.makeIterator()
            for _ in 0..<Self.loadLimit {
                guard let key = remaining.next() else { break }
                enqueueRefresh(key, generation: current, into: &group)
            }
            while try await group.next() != nil {
                guard !Task.isCancelled, generation == current else { group.cancelAll(); return }
                if let key = remaining.next() { enqueueRefresh(key, generation: current, into: &group) }
            }
        }
    }

    private func enqueueRefresh(_ key: String, generation current: UInt64, into group: inout ThrowingTaskGroup<Void, any Error>) {
        guard !Task.isCancelled, generation == current, openKeys.contains(key), !group.isCancelled else { return }
        let reading = reading(key, priority: .background)
        group.addTask { try await Self.end(of: reading) }
    }

    /// Returns when `reading` ends, or as soon as who waits is cancelled, and never cuts it.
    private static func end(of reading: Task<Void, any Error>) async throws {
        let (ended, continuation) = AsyncStream<Void>.makeStream()
        Task { _ = await reading.result; continuation.finish() }
        for await _ in ended {}
        try Task.checkCancellation()
        try await reading.value
    }

    /// Reads the open views this device holds, each with the version it holds, without waiting for
    /// the Mac to say which changed.
    private func readWhatWasHeld(_ keys: [String]) {
        for key in keys {
            if let answered = answeredAt[key], answered >= behindSince { continue }
            _ = reading(key, priority: .interactive)
        }
    }

    private func fallBehind(at instant: ContinuousClock.Instant = .now) {
        behind = true
        behindSince = max(behindSince, instant)
        askedAhead = askedAhead.filter { !$0.value.failed }
    }

    /// The rows `list` has on screen now, none once it leaves it. What they lead to is asked for in
    /// advance, a few at a time and after everything the user is waiting for.
    public func show(_ rows: [ScreenInSight], in list: String) {
        inSight[list] = rows.isEmpty ? nil : rows
        askAhead()
    }

    private func askAhead() {
        guard active, !resting, !behind, !inSight.isEmpty, mayAskAhead(),
              !inFlightLoads.values.contains(where: { $0.priority == .interactive }) else { return }
        for row in inSight.sorted(by: { $0.key < $1.key }).flatMap(\.value) {
            guard askingAhead.count < Self.aheadAtOnce else { return }
            let key = row.key.rawValue
            guard Self.validViewKey(key), !openKeys.contains(key), askingAhead[key] == nil, !isAhead(row) else { continue }
            let alreadyHeld = askedAhead[key] == nil && documents[key] != nil
            askedAhead[key] = AskedAhead(mark: row.mark, answeredAt: alreadyHeld ? confirmedAt : nil)
            keepAhead(key)
            if !alreadyHeld { askingAhead[key] = Task { await self.askAhead(key) } }
        }
    }

    private func isAhead(_ row: ScreenInSight) -> Bool {
        guard let asked = askedAhead[row.key.rawValue], asked.mark == row.mark else { return false }
        return asked.failed || documents[row.key.rawValue] != nil
    }

    private func askAhead(_ key: String) async {
        do {
            _ = try await load(key, known: versions[key], priority: .background)
            askedAhead[key]?.answeredAt = now()
        } catch is CancellationError { askedAhead[key] = documents[key] == nil ? nil : AskedAhead(mark: nil) }
        catch { askedAhead[key]?.failed = true }
        askingAhead[key] = nil
        askAhead()
    }

    private func keepAhead(_ key: String) {
        aheadOrder.removeAll { $0 == key }
        aheadOrder.append(key)
        let wanted = Set(inSight.values.joined().map(\.key.rawValue))
        while aheadOrder.count > Self.aheadKept, let oldest = aheadOrder.firstIndex(where: { !wanted.contains($0) && !openKeys.contains($0) }) {
            let gone = aheadOrder.remove(at: oldest)
            let wasOnlyAhead = isOnlyAhead(gone)
            askedAhead[gone] = nil
            if wasOnlyAhead { documents[gone] = nil; versions[gone] = nil }
        }
    }

    /// No screen shows it and no other view brought it: it is here only in case it is opened.
    private func isOnlyAhead(_ key: String) -> Bool {
        askedAhead[key] != nil && !followedKeys.contains(key) && !embedded.values.contains { $0.contains(key) }
    }

    private func cutReadings() {
        for reading in readings.values { reading.task?.cancel() }
        readings.removeAll()
    }

    private func reading(_ key: String, priority: LoadPriority) -> Task<Void, any Error> {
        if let task = readings[key]?.task { return task }
        let id = UUID()
        readings[key] = Reading(id: id)
        let task = Task.immediate {
            defer { if readings[key]?.id == id { readings[key] = nil } }
            try await read(key, priority: priority)
        }
        if readings[key]?.id == id { readings[key]?.task = task }
        return task
    }

    private func read(_ key: String, priority: LoadPriority) async throws {
        try Task.checkCancellation()
        guard openKeys.contains(key) else { return }
        let wasMissing = versions[key] == nil
        do { _ = try await load(key, known: versions[key], priority: priority) }
        catch FeedError.missingView { return }
        catch is CancellationError where !Task.isCancelled {
            // Its screen closed meanwhile: the others still have to be read.
            return
        } catch where FeedError.isUnreadable(error) {
            guard !Task.isCancelled, openKeys.contains(key) else { return }
            unreadable.insert(key)
            documents[key] = nil; versions[key] = nil
            saved?.forget(key)
            emit(.stale([key]))
            publish(reset: false)
            return
        }
        guard !Task.isCancelled, openKeys.contains(key) else { return }
        if wasMissing, documents[key] != nil { emit(.stale([key])) }
    }

    /// A Mac from before capabilities refuses a question that names them.
    private static func isInvalidRequest(_ error: any Error) -> Bool {
        switch error {
        case APIError.unexpected(status: 400), APIError.server(status: 400, kind: _, detail: _, reasons: _): true
        default: false
        }
    }

    private static func isMissingView(_ error: any Error) -> Bool {
        switch error {
        case APIError.unexpected(status: 404), APIError.server(status: 404, kind: _, detail: _, reasons: _):
            return true
        case FeedError.missingView:
            return true
        default:
            return false
        }
    }

    @discardableResult
    private func updateCapabilities(from service: ViewService?) -> Bool {
        let offered = service?.capabilities ?? []
        rememberOffer(offered)
        return setCapabilities(Self.understood(offered))
    }

    private static func understood(_ offered: [String]) -> [String] {
        implementedCapabilities.intersection(offered).sorted()
    }

    private func rememberOffer(_ offered: [String]) {
        guard offered != lastOffered else { return }
        lastOffered = offered
        saved?.offers(offered)
    }

    private func learnOffer() {
        guard active, case .unknown = offer else { return }
        let id = UUID(), saved = saved, transport = transport, client = client, lang = lang
        offer = .learning(id, Task { [weak self] in
            let result: Result<[String], any Error>
            if let known = await saved?.offered() {
                result = .success(known)
            } else {
                do {
                    let reply = try await transport.fetchChanges(client: client, lang: lang, wait: 0, cursor: nil, views: [], capabilities: [])
                    result = .success(reply.service?.capabilities ?? [])
                } catch { result = .failure(error) }
            }
            await self?.learned(result, by: id)
        })
    }

    /// A Mac that refuses the question offers nothing. One that did not answer is asked again by the
    /// next view, and the ones that waited fail as their own request would have.
    private func learned(_ result: Result<[String], any Error>, by id: UUID) {
        guard active, case .learning(id, _) = offer else { return }
        switch result {
        case .success(let offered):
            rememberOffer(offered)
            startAsking(Self.understood(offered))
        case .failure(let error) where Self.isInvalidRequest(error) || Self.isMissingView(error):
            startAsking([])
        case .failure(let error):
            offer = .unknown
            for (request, load) in inFlightLoads { completeLoad(request, id: load.id, result: .failure(error)) }
            // What is already on screen has only the poll to be confirmed by.
            if openKeys.contains(where: { documents[$0] != nil }) { startAsking([]) }
        }
    }

    private func startAsking(_ announced: [String]) {
        offer = .known
        capabilities = announced
        for request in inFlightLoads.keys { inFlightLoads[request]?.capabilities = announced }
        admitLoads()
        restartFeedWhenOpensSettle()
    }

    @discardableResult
    private func setCapabilities(_ next: [String]) -> Bool {
        guard next != capabilities else { return false }
        capabilities = next
        epochGeneration &+= 1
        restartRecovery()
        cursor = nil; feedOwnsCursor = false
        unreadable.removeAll()
        forgetViews()
        resetLoads()
        emit(.reset)
        publish(reset: true)
        restartFeed()
        return true
    }

    /// Opening a new view after an ended/failed feed starts a fresh poll for the current union. What
    /// is held is kept: the poll names the views that changed meanwhile, and only those are read.
    public func reconnect() {
        fallBehind()
        if case .learning(_, let task) = offer {
            task.cancel()
            offer = .unknown
        }
        unreadable.removeAll()
        restartRecovery(); resetLoads(); restartFeed()
        guard active else { return }
        announceReconnection()
    }

    private func announceReconnection() {
        for continuation in reconnectionSubscribers.values { continuation.yield() }
    }

    /// The connection to the Mac is back since `opened`: ask what changed now, instead of when the
    /// poll that is holding ends or the one that failed goes again. What it already answered over
    /// this connection is not read again.
    public func catchUp(since opened: ContinuousClock.Instant = .now) {
        fallBehind(at: opened)
        if !askingAtOnce { restartFeed() }
    }

    static func validViewKey(_ key: String) -> Bool {
        ViewRoute.parse(key) != nil
    }
}

private enum ViewLoadContext {
    @TaskLocal static var priority: FeedSession.LoadPriority = .interactive
}

private extension ViewDocument {
    func firstCards(savedAt: Date?) -> [ViewDocument] {
        firstCards.map { card in
            var card = card
            card.savedAt = savedAt
            return card
        }
    }
}
