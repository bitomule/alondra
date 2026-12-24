@testable import AlondraTransport
import Synchronization
import Testing

/// Real time the test moves by hand. The first wait is where the app is suspended for an hour.
private final class SuspendingTime: Sendable {
    private struct State {
        var now = ContinuousClock().now
        var suspended = false
    }
    private let state = Mutex(State())
    var now: ContinuousClock.Instant { state.withLock { $0.now } }

    func suspend(for duration: Duration) { state.withLock { $0.now = $0.now.advanced(by: duration) } }

    func wait(_ duration: Duration) {
        state.withLock { state in
            state.now = state.now.advanced(by: state.suspended ? duration : .seconds(3600))
            state.suspended = true
        }
    }

    var clock: RunningClock {
        RunningClock(real: { self.now }, pause: { self.wait($0) })
    }
}

@Suite struct RunningClockTests {
    @Test func aWaitCountsOnlyTheTimeTheProcessRan() async throws {
        let time = SuspendingTime()
        let clock = time.clock
        let started = clock.now(), startedReally = time.now

        try await clock.sleep(for: .seconds(10))

        #expect(started.duration(to: clock.now()) == .seconds(10))
        #expect(startedReally.duration(to: time.now) == .seconds(3608), "two slices stand for the hour away")
    }

    // spec: app-resend/delivery/suspension-does-not-count [unit]
    @Test func aMutationsDeadlineStopsWhileTheAppIsSuspended() throws {
        let time = SuspendingTime()
        let budget = MutationBudget(clock: RequestClock(time.clock), duration: .seconds(120), knownDispatched: false)

        time.suspend(for: .seconds(3600))

        #expect(budget.interruption == nil)
        #expect(try budget.remaining(cap: .seconds(600)) == .seconds(118))
    }
}
