// implements: phone-connection
/// Whether the paired Mac is answering this device right now: the one value every connection
/// indicator in the apps derives from. Whether a screen has saved data to show is the screen's
/// business; this only says whether that data is live.
public enum ConnectionState: Equatable, Sendable {
    /// Nothing has answered yet since the app started, the network came back or the person retried.
    case connecting
    /// The Mac answered, and nothing that began after that answer has failed for good.
    case connected(ConnectionRoute)
    case unreachable(ConnectionProblem)

    public var problem: ConnectionProblem? {
        if case .unreachable(let problem) = self { problem } else { nil }
    }

    public var isConnected: Bool {
        if case .connected = self { true } else { false }
    }

    public var isUnreachable: Bool { problem != nil }
}

/// The rules that move `ConnectionState`, fed with every request's outcome and the transport's own
/// notices in the order they happen. Each request takes a ticket when it starts; a failure only
/// counts when its request began after the latest fresh start (an answer, the network coming back,
/// a retry), so a slow request that gives up after the Mac already answered something newer never
/// says it is gone.
///
/// A problem that usually clears by itself (the Mac or the server being slow, busy or restarting)
/// is not shown at once: the state stays `connecting` until `noticeAfter` has passed without an
/// answer, which whoever owns the clock reports with `.noticeDue`. Problems the person has to act
/// on, and the device having no network, show at once.
public struct ConnectionMachine: Equatable, Sendable {
    /// How long the Mac must go without answering before the person is told why.
    public static let noticeAfter = Duration.seconds(30)

    public enum Event: Equatable, Sendable {
        case answered(ConnectionRoute)
        /// The live connection moved to another path; it says nothing about whether the Mac answers.
        case routeChanged(ConnectionRoute)
        case failed(ConnectionProblem, ticket: UInt64)
        /// The transport reports its live connection to the Mac dropped.
        case transportLost
        /// The transport is connected to the Mac again.
        case transportRecovered(ConnectionRoute)
        /// The app let its connection go in the background: nothing failed, and nothing asked
        /// before says whether the Mac answers now.
        case released
        case networkLost
        case networkBack
        case retrying
        /// `noticeAfter` went by without the Mac answering.
        case noticeDue
    }

    public private(set) var state: ConnectionState = .connecting
    private var issued: UInt64 = 0
    private var freshFrom: UInt64 = 0
    /// The problem seen since the last answer that is not shown yet.
    private var withheld: ConnectionProblem?
    /// The problem that was shown when the person retried: the next failure shows it again at once.
    private var retriedFrom: ConnectionProblem?

    public init() {}

    /// Whether a problem is waiting for `noticeAfter` to be shown.
    public var awaitingNotice: Bool { withheld != nil }

    /// The ticket for a request starting now.
    public mutating func begin() -> UInt64 {
        issued += 1
        return issued
    }

    public mutating func handle(_ event: Event) {
        switch event {
        case .answered(let route), .transportRecovered(let route):
            startFresh()
            state = .connected(route)
        case .routeChanged(let route):
            guard state.isConnected else { return }
            state = .connected(route)
        case .failed(let problem, let ticket):
            guard ticket > freshFrom, problem != .deviceStorage else { return }
            fail(problem)
        case .transportLost:
            guard state.isConnected else { return }
            withheld = .macNotAnswering
            state = .connecting
        case .released:
            guard !state.isUnreachable else { return }
            startFresh()
            state = .connecting
        case .networkLost:
            startFresh()
            state = .unreachable(.noInternet)
        case .networkBack:
            if state.problem?.needsAction == true { return }
            tryAgain()
        case .retrying:
            tryAgain()
        case .noticeDue:
            guard let problem = withheld else { return }
            withheld = nil
            state = .unreachable(problem)
        }
    }

    private mutating func fail(_ problem: ConnectionProblem) {
        guard !Self.showsAtOnce(problem), retriedFrom == nil, !state.isUnreachable else {
            withheld = nil
            retriedFrom = nil
            state = .unreachable(problem)
            return
        }
        withheld = problem
    }

    /// Already unreachable, the next failure says so again: the person sees it trying, not
    /// «Connecting…» for a Mac that was already not answering.
    private mutating func tryAgain() {
        let shown = state.problem
        startFresh()
        guard !state.isConnected else { return }
        state = .connecting
        retriedFrom = shown
    }

    private mutating func startFresh() {
        freshFrom = issued
        withheld = nil
        retriedFrom = nil
    }

    private static func showsAtOnce(_ problem: ConnectionProblem) -> Bool {
        problem == .noInternet || problem.needsAction || !isPassing(problem)
    }

    /// Problems that usually clear on their own: the Mac or the server being slow or busy.
    public static func isPassing(_ problem: ConnectionProblem) -> Bool {
        switch problem {
        case .macNotAnswering, .serverUnreachable, .accessNotConfirmed, .unexpected: true
        default: false
        }
    }
}
