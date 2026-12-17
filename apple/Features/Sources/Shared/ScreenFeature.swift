import AlondraContract
import AlondraFeed
import ComposableArchitecture
import Foundation

/// Loads one server view and keeps it current: the load and refresh plumbing every screen
/// embeds, with no rendering. The screen starts it from `.task`, so it stops when the screen leaves.
/// A load that fails is tried again on its own, slower each time, and at once when the app
/// retries the connection; what was already shown stays on screen meanwhile. A failure that
/// usually clears by itself is never the screen's to show: the connection state says why the Mac
/// is not answering, once it has gone long enough without.
@Reducer
public struct ScreenFeature: Sendable {
    public init() {}

    @ObservableState
    public struct State: Equatable {
        /// What a screen with nothing to show says while the Mac answers; why it does not answer
        /// is the connection state's to say.
        public static var failure: String { String(localized: "Couldn’t load this from your Mac. Try again.") }

        public enum Phase: Equatable, Sendable {
            case loading
            case loaded
            case missing
            case failed(String)
        }

        public let key: ViewKey
        public var document: ViewDocument?
        public var phase = Phase.loading
        /// Loads tried since the last document, only to space out the next retry.
        public var attempt = 0

        public init(key: ViewKey) { self.key = key }
    }

    public enum Action: Equatable {
        case task
        case retry
        case stop
        case loaded(ViewDocument)
        case missing
        case failed(String)
        case loadFailed(ConnectionProblem)
        /// The observation ended on its own, without an error and without the screen stopping it.
        case ended
    }

    @Dependency(\.viewsClient) var viewsClient
    @Dependency(\.continuousClock) var clock
    @Dependency(\.withRandomNumberGenerator) var withRandomNumberGenerator
    /// One per view: a screen stopping or reloading its own view never cancels another screen's,
    /// which TCA would otherwise do for every screen below it (a card's detail under the queue).
    private enum CancelID: Hashable { case observe(String), retry(String) }

    public var body: some ReducerOf<Self> {
        Reduce { state, action in
            switch action {
            case .task, .retry:
                if state.document == nil { state.phase = .loading }
                return .run { [viewsClient, key = state.key] send in
                    do {
                        for try await fetch in viewsClient.observe(key) {
                            if case .document(let document) = fetch { await send(.loaded(document)) }
                        }
                    } catch ViewsClientError.missingView {
                        return await send(.missing)
                    } catch is CancellationError where Task.isCancelled {
                        return
                    } catch {
                        return await send(.loadFailed(viewsClient.problem(error)))
                    }
                    guard !Task.isCancelled else { return }
                    await send(.ended)
                }
                .cancellable(id: CancelID.observe(state.key.rawValue), cancelInFlight: true)
            case .ended:
                guard state.document == nil else { return .none }
                state.phase = .failed(State.failure)
                return .none
            case .stop:
                return .merge(.cancel(id: CancelID.observe(state.key.rawValue)), .cancel(id: CancelID.retry(state.key.rawValue)))
            case .loaded(let document):
                guard document.key == state.key.rawValue else { return .none }
                state.document = document
                state.phase = .loaded
                state.attempt = 0
                return .cancel(id: CancelID.retry(state.key.rawValue))
            case .missing:
                state.document = nil
                state.phase = .missing
                return .none
            case .failed(let message):
                state.phase = .failed(message)
                state.attempt += 1
                return retryLater(state)
            case .loadFailed(let problem):
                state.attempt += 1
                if !ConnectionMachine.isPassing(problem) || problem == .unexpected {
                    state.phase = .failed(State.failure)
                }
                return retryLater(state)
            }
        }
    }

    /// Waits out the backoff for this many failures, or less if the app retries the connection
    /// or the Mac starts answering again.
    private func retryLater(_ state: State) -> Effect<Action> {
        let random = withRandomNumberGenerator { Double.random(in: 0...1, using: &$0) }
        let delay = ConnectionBackoff.standard.delay(attempt: state.attempt - 1, random: random)
        return .run { [clock, viewsClient] send in
            await viewsClient.waitToRetry(after: delay, clock: clock)
            guard !Task.isCancelled else { return }
            await send(.retry)
        }
        .cancellable(id: CancelID.retry(state.key.rawValue), cancelInFlight: true)
    }
}
