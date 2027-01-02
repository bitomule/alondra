// implements: phone-connection/measurements
import AlondraTransport
import Synchronization

/// The app from the moment it opens, or comes back to the front, until a screen its Mac answered
/// after that is on screen. One for all its Macs: the first screen of any of them ends the wait.
public final class AppOpening: Sendable {
    private struct Wait {
        let opened: ContinuousClock.Instant
        var readingPairings: [RequestTrace.Span] = []
    }

    private let now: @Sendable () -> ContinuousClock.Instant
    private let wait = Mutex<Wait?>(nil)

    public init(now: @escaping @Sendable () -> ContinuousClock.Instant = { ContinuousClock.now }) { self.now = now }

    public func opened() {
        let at = now()
        wait.withLock { $0 = Wait(opened: at) }
    }

    /// The app left the front before any screen arrived.
    public func left() { wait.withLock { $0 = nil } }

    public func readPairings(since start: ContinuousClock.Instant) {
        let span = RequestTrace.Span(part: .pairings, start: start, end: now())
        wait.withLock { $0?.readingPairings.append(span) }
    }

    var openedAt: ContinuousClock.Instant? { wait.withLock { $0?.opened } }

    /// Ends the wait that began at `opened` and returns what was spent reading the paired Macs; nil
    /// when another screen ended it, or the app left.
    func end(openedAt opened: ContinuousClock.Instant) -> [RequestTrace.Span]? {
        wait.withLock { wait in
            guard let current = wait, current.opened == opened else { return nil }
            wait = nil
            return current.readingPairings
        }
    }
}
