import AlondraContract
import AlondraFeatures
import AlondraFeed
import AlondraTransport
import ComposableArchitecture
import XCTest

final class ScreenFeatureTests: XCTestCase {
    private struct Boom: Error {}

    private func store(
        observing stream: AsyncThrowingStream<ViewFetch, any Error>
    ) -> TestStoreOf<ScreenFeature> {
        TestStore(initialState: ScreenFeature.State(key: .tasks)) { ScreenFeature() } withDependencies: {
            $0.viewsClient.observe = { _ in stream }
        }
    }

    @MainActor
    func testShowsEachDocumentTheViewDeliversInOrder() async throws {
        let first = try Fixtures.document("tasks-ios", version: "v1")
        let second = try Fixtures.document("tasks-ios", version: "v2")
        let (stream, input) = AsyncThrowingStream<ViewFetch, any Error>.makeStream()
        let store = store(observing: stream)

        await store.send(.task)
        input.yield(.document(first))
        await store.receive(\.loaded) { $0.document = first; $0.phase = .loaded }
        input.yield(.document(second))
        await store.receive(\.loaded) { $0.document = second }
        input.finish()
        await store.receive(\.ended)
        await store.finish()
    }

    // spec: phone-connection/measurements/a-screen-that-opens-leaves-the-time-of-each-part
    @MainActor
    func testAScreenIsMeasuredOnceItsFirstFrameWithContentIsDrawn() async throws {
        let opened = LockIsolated<[ScreenObservation]>([])
        let openings = ScreenOpenings(record: { observation in opened.withValue { $0.append(observation) } })
        let store = store(observing: AsyncThrowingStream { _ in })
        store.dependencies.screenOpenings = openings
        openings.tapped(.tasks)

        await store.send(.loaded(try Fixtures.document("tasks-ios"))) { $0.document = try Fixtures.document("tasks-ios"); $0.phase = .loaded }
        XCTAssertEqual(opened.value, [])
        await store.send(.drawn)
        XCTAssertEqual(opened.value.map(\.screen), ["tasks"])
    }

    @MainActor
    func testTheContentCountsAsDrawnAfterItsFrameLeavesTheApp() {
        let steps = LockIsolated<[String]>([])
        FrameCommit.after { steps.withValue { $0.append("drawn") } }
        let coreAnimationOrder = 2_000_000
        let moments: CFRunLoopActivity = [.beforeWaiting, .exit]
        let commit = CFRunLoopObserverCreateWithHandler(nil, moments.rawValue, false, coreAnimationOrder) { _, _ in
            steps.withValue { $0.append("frame") }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), commit, .commonModes)
        RunLoop.main.perform {}
        CFRunLoopRunInMode(.defaultMode, 0, false)
        XCTAssertEqual(steps.value, ["frame", "drawn"])
    }

    @MainActor
    func testTheContentCountsAsDrawnWithoutWaitingForSomethingElseToWakeTheApp() {
        // The work other tests leave behind wakes the common modes, never this one.
        let alone = CFRunLoopMode("alone" as CFString)
        let steps = LockIsolated<[String]>([])
        let goingToSleep = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, false, 2_000_000) { _, _ in
            MainActor.assumeIsolated {
                FrameCommit.after(in: alone) {
                    steps.withValue { $0.append("drawn") }
                    CFRunLoopStop(CFRunLoopGetMain())
                }
            }
        }
        let somethingElse = CFRunLoopTimerCreateWithHandler(nil, CFAbsoluteTimeGetCurrent() + 5, 0, 0, 0) { _ in
            steps.withValue { $0.append("woken") }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), goingToSleep, alone)
        CFRunLoopAddTimer(CFRunLoopGetMain(), somethingElse, alone)
        CFRunLoopRunInMode(alone, 60, false)
        CFRunLoopTimerInvalidate(somethingElse)
        XCTAssertEqual(steps.value, ["drawn"])
    }

    @MainActor
    func testIgnoresADocumentThatBelongsToAnotherKey() async throws {
        let home = try Fixtures.document("home-ios")
        let (stream, input) = AsyncThrowingStream<ViewFetch, any Error>.makeStream()
        let store = store(observing: stream)

        await store.send(.task)
        input.yield(.document(home))
        await store.receive(\.loaded)
        input.finish()
        await store.receive(\.ended) { $0.phase = .failed("Couldn’t load this from your Mac. Try again.") }
        await store.finish()
        XCTAssertNil(store.state.document, "a document for another key is never shown, and the screen says it could not load")
    }

    @MainActor
    func testAViewTheAppCannotReadAsksForAnUpdateAndDoesNotBlameTheMac() async throws {
        let (stream, input) = AsyncThrowingStream<ViewFetch, any Error>.makeStream()
        let store = store(observing: stream)

        await store.send(.task)
        input.finish(throwing: ViewsClientError.unreadable)
        await store.receive(\.failed) {
            $0.phase = .failed("This version of the app can’t show this. Update the app.")
            $0.attempt = 1
        }
        await store.send(.stop)
        await store.finish()
    }

    /// The feed cancelling a load under the screen is not the screen leaving: before, the
    /// cancellation was swallowed and the screen kept its placeholder forever.
    @MainActor
    func testACancellationTheScreenDidNotAskForSaysItCouldNotLoad() async throws {
        let (stream, input) = AsyncThrowingStream<ViewFetch, any Error>.makeStream()
        let store = store(observing: stream)

        await store.send(.task)
        input.finish(throwing: CancellationError())
        await store.receive(\.loadFailed) {
            $0.phase = .failed("Couldn’t load this from your Mac. Try again.")
            $0.attempt = 1
        }
        await store.send(.stop)
        await store.finish()
    }

    /// The user's question 2 of 4 stayed on its placeholder. Opening it hid the queue, whose screen
    /// stopped its own view; with one cancel id for every screen, TCA cancelled the detail's
    /// observation too, since every effect below a screen is also registered under it.
    @MainActor
    func testAScreenStoppingItsViewNeverStopsAScreenOpenedBelowIt() async throws {
        let card = try Fixtures.card(Fixtures.questionID)
        let detailKey = ViewKey.card(Fixtures.questionID)
        let (detail, deliver) = AsyncThrowingStream<ViewFetch, any Error>.makeStream()
        let (queue, closeQueue) = AsyncThrowingStream<ViewFetch, any Error>.makeStream()
        var layers = Layers.State()
        layers.details.append(ScreenFeature.State(key: detailKey))
        let store = TestStore(initialState: layers) { Layers() } withDependencies: {
            $0.viewsClient.observe = { key in key == .home ? queue : detail }
        }
        store.exhaustivity = .off

        await store.send(.queue(.task))
        await store.send(.details(.element(id: detailKey.rawValue, action: .task)))
        await store.send(.queue(.stop))
        deliver.yield(.document(card))
        await store.receive(\.details[id: detailKey.rawValue].loaded)
        XCTAssertEqual(store.state.details[id: detailKey.rawValue]?.phase, .loaded)
        deliver.finish()
        closeQueue.finish()
        await store.skipReceivedActions()
        await store.finish()
    }

    @MainActor
    func testAKeyTheDaemonStoppedServingIsReportedMissingAndDropsTheStaleDocument() async throws {
        let first = try Fixtures.document("tasks-ios")
        let (stream, input) = AsyncThrowingStream<ViewFetch, any Error>.makeStream()
        let store = store(observing: stream)

        await store.send(.task)
        input.yield(.document(first))
        await store.receive(\.loaded) { $0.document = first; $0.phase = .loaded }
        input.finish(throwing: ViewsClientError.missingView)
        await store.receive(\.missing) { $0.document = nil; $0.phase = .missing }
        await store.finish()
    }

    @MainActor
    func testAFailureKeepsWhatWasShownAndRetryObservesAgain() async throws {
        let first = try Fixtures.document("tasks-ios", version: "v1")
        let again = try Fixtures.document("tasks-ios", version: "v2")
        let message = "Couldn’t load this from your Mac. Try again."
        let streams = LockIsolated([
            AsyncThrowingStream<ViewFetch, any Error> { continuation in
                continuation.yield(.document(first))
                continuation.finish(throwing: Boom())
            },
            AsyncThrowingStream<ViewFetch, any Error> { continuation in
                continuation.yield(.document(again))
                continuation.finish()
            },
        ])
        let events = AppEvents()
        let store = TestStore(initialState: ScreenFeature.State(key: .tasks)) {
            ScreenFeature()
        } withDependencies: {
            $0.viewsClient.observe = { _ in streams.withValue { $0.removeFirst() } }
            $0.viewsClient.reconnections = { events.stream() }
        }

        await store.send(.task)
        await store.receive(\.loaded) { $0.document = first; $0.phase = .loaded }
        await store.receive(\.loadFailed) { $0.phase = .failed(message); $0.attempt = 1 }
        await events.fire()
        await store.receive(\.retry)
        await store.receive(\.loaded) { $0.document = again; $0.phase = .loaded; $0.attempt = 0 }
        await store.receive(\.ended)
        await store.finish()
    }

    /// The iPhone stayed on «saved data · connection lost» until the app was killed: a failed
    /// observation was never tried again, whatever happened to the network.
    @MainActor
    // spec: app-resend/delivery/retries-on-events
    func testAFailedScreenTriesAgainEachTimeTheMacAnswersAndNeverByItself() async throws {
        let document = try Fixtures.document("tasks-ios")
        let attempts = LockIsolated(0)
        let events = AppEvents()
        let store = TestStore(initialState: ScreenFeature.State(key: .tasks)) {
            ScreenFeature()
        } withDependencies: {
            $0.viewsClient.observe = { _ in
                let attempt = attempts.withValue { $0 += 1; return $0 }
                return AsyncThrowingStream { continuation in
                    if attempt < 3 { continuation.finish(throwing: Boom()) } else { continuation.yield(.document(document)) }
                }
            }
            $0.viewsClient.reconnections = { events.stream() }
        }
        let message = "Couldn’t load this from your Mac. Try again."

        await store.send(.task)
        await store.receive(\.loadFailed) { $0.phase = .failed(message); $0.attempt = 1 }
        await events.fire()
        await store.receive(\.retry) { $0.phase = .loading }
        await store.receive(\.loadFailed) { $0.phase = .failed(message); $0.attempt = 2 }
        XCTAssertEqual(attempts.value, 2, "nothing but an event makes it try again")
        await events.fire()
        await store.receive(\.retry) { $0.phase = .loading }
        await store.receive(\.loaded) { $0.document = document; $0.phase = .loaded; $0.attempt = 0 }
        await store.send(.stop)
        await store.finish()
    }

    @MainActor
    func testAFailedScreenTriesAgainAtOnceWhenTheAppRetriesTheConnection() async throws {
        let document = try Fixtures.document("tasks-ios")
        let attempts = LockIsolated(0)
        let (reconnections, reconnect) = AsyncStream<Void>.makeStream()
        let store = TestStore(initialState: ScreenFeature.State(key: .tasks)) {
            ScreenFeature()
        } withDependencies: {
            $0.viewsClient.observe = { _ in
                let attempt = attempts.withValue { $0 += 1; return $0 }
                return AsyncThrowingStream { continuation in
                    if attempt == 1 { continuation.finish(throwing: Boom()) } else { continuation.yield(.document(document)) }
                }
            }
            $0.viewsClient.reconnections = { reconnections }
        }

        await store.send(.task)
        await store.receive(\.loadFailed) { $0.phase = .failed("Couldn’t load this from your Mac. Try again."); $0.attempt = 1 }
        reconnect.yield()
        await store.receive(\.retry) { $0.phase = .loading }
        await store.receive(\.loaded) { $0.document = document; $0.phase = .loaded; $0.attempt = 0 }
        await store.send(.stop)
        await store.finish()
    }

    @MainActor
    func testLeavingTheScreenStopsObserving() async throws {
        let (stream, input) = AsyncThrowingStream<ViewFetch, any Error>.makeStream()
        let stopped = expectation(description: "the daemon feed for this key is released")
        input.onTermination = { _ in stopped.fulfill() }
        let store = store(observing: stream)

        let observing = await store.send(.task)
        await observing.cancel()
        await fulfillment(of: [stopped], timeout: 10)
    }

    /// At the office every network hiccup put «Couldn’t load this from your Mac» on screen, though
    /// the next try a second later worked.
    @MainActor
    func testAPassingFailureKeepsLoadingAndLeavesTheCauseToTheConnectionState() async throws {
        let document = try Fixtures.document("tasks-ios")
        let attempts = LockIsolated(0)
        let events = AppEvents()
        let store = TestStore(initialState: ScreenFeature.State(key: .tasks)) {
            ScreenFeature()
        } withDependencies: {
            $0.viewsClient.observe = { _ in
                let attempt = attempts.withValue { $0 += 1; return $0 }
                return AsyncThrowingStream { continuation in
                    if attempt <= 3 { continuation.finish(throwing: URLError(.networkConnectionLost)) }
                    else { continuation.yield(.document(document)) }
                }
            }
            $0.viewsClient.problem = { _ in .serverUnreachable }
            $0.viewsClient.reconnections = { events.stream() }
        }

        await store.send(.task)
        await store.receive(\.loadFailed) { $0.attempt = 1 }
        await events.fire()
        await store.receive(\.retry)
        await store.receive(\.loadFailed) { $0.attempt = 2 }
        await events.fire()
        await store.receive(\.retry)
        await store.receive(\.loadFailed) { $0.attempt = 3 }
        await events.fire()
        await store.receive(\.retry)
        await store.receive(\.loaded) { $0.document = document; $0.phase = .loaded; $0.attempt = 0 }
        await store.send(.stop)
        await store.finish()
    }

    @MainActor
    func testAPassingFailureKeepsTheShownDocumentWithoutAnError() async throws {
        let first = try Fixtures.document("tasks-ios", version: "v1")
        let again = try Fixtures.document("tasks-ios", version: "v2")
        let streams = LockIsolated([
            AsyncThrowingStream<ViewFetch, any Error> { continuation in
                continuation.yield(.document(first))
                continuation.finish(throwing: OperationError.outcomeUnknown)
            },
            AsyncThrowingStream<ViewFetch, any Error> { continuation in continuation.yield(.document(again)) },
        ])
        let events = AppEvents()
        let store = TestStore(initialState: ScreenFeature.State(key: .tasks)) {
            ScreenFeature()
        } withDependencies: {
            $0.viewsClient.observe = { _ in streams.withValue { $0.removeFirst() } }
            $0.viewsClient.problem = { _ in .macNotAnswering }
            $0.viewsClient.reconnections = { events.stream() }
        }

        await store.send(.task)
        await store.receive(\.loaded) { $0.document = first; $0.phase = .loaded }
        await store.receive(\.loadFailed) { $0.attempt = 1 }
        await events.fire()
        await store.receive(\.retry)
        await store.receive(\.loaded) { $0.document = again; $0.attempt = 0 }
        await store.send(.stop)
        await store.finish()
    }
}

/// The app's events, as a screen that failed hears them: each wait gets its own stream, and
/// `fire` reaches the next one even when the screen has not started waiting yet.
final class AppEvents: Sendable {
    private let waits = AsyncStream<AsyncStream<Void>.Continuation>.makeStream()

    func stream() -> AsyncStream<Void> {
        let (stream, continuation) = AsyncStream<Void>.makeStream()
        waits.continuation.yield(continuation)
        return stream
    }

    func fire() async {
        for await wait in waits.stream {
            wait.yield()
            return
        }
    }
}

/// A screen with others opened below it, as the queue has its cards and a card its detail.
@Reducer
private struct Layers {
    @ObservableState
    struct State: Equatable {
        var queue = ScreenFeature.State(key: .home)
        var details = IdentifiedArray<String, ScreenFeature.State>(id: \.key.rawValue)
    }

    enum Action {
        case queue(ScreenFeature.Action)
        case details(IdentifiedAction<String, ScreenFeature.Action>)
    }

    var body: some ReducerOf<Self> {
        Scope(state: \.queue, action: \.queue) { ScreenFeature() }
        EmptyReducer().forEach(\.details, action: \.details) { ScreenFeature() }
    }
}
