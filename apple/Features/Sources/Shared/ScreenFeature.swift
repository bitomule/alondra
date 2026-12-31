// implements: app-resend
// implements: phone-connection/measurements
import AlondraContract
import AlondraFeed
import ComposableArchitecture
import Foundation

/// Loads one server view and keeps it current: the load and refresh plumbing every screen
/// embeds, with no rendering. The screen starts it from `.task`, so it stops when the screen leaves.
/// A load that fails is tried again when the Mac answers or the app retries the
/// connection; what was already shown stays on screen meanwhile. A failure that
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

        /// What it says when the app is what cannot read the answer, so nobody looks for the fault in the Mac.
        public static var unreadable: String { String(localized: "This version of the app can’t show this. Update the app.") }

        public static func failure(for error: any Error) -> String {
            error as? ViewsClientError == .unreadable ? unreadable : failure
        }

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
        /// The first frame with the content is on screen.
        case drawn
    }

    @Dependency(\.viewsClient) var viewsClient
    @Dependency(\.screenOpenings) var openings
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
                    } catch ViewsClientError.unreadable {
                        return await send(.failed(State.unreadable))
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
            case .drawn:
                openings.drawn(state.key)
                return .none
            case .stop:
                return Self.stopObserving(state.key)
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

    /// Ends what observes `key`, for a screen that goes on to show another key.
    static func stopObserving(_ key: ViewKey) -> Effect<Action> {
        .merge(.cancel(id: CancelID.observe(key.rawValue)), .cancel(id: CancelID.retry(key.rawValue)))
    }

    /// Waits for the Mac to answer or the app to retry the connection.
    private func retryLater(_ state: State) -> Effect<Action> {
        .run { [viewsClient] send in
            await viewsClient.waitToRetry()
            guard !Task.isCancelled else { return }
            await send(.retry)
        }
        .cancellable(id: CancelID.retry(state.key.rawValue), cancelInFlight: true)
    }
}
