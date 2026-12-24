// implements: app-resend
import Foundation
import Synchronization

/// Time that passes only while this process runs, for the deadlines of requests. A wait sleeps in
/// short slices and a gap between two readings counts for two slices at most, so the hours the app
/// spends suspended, or the device asleep, use up none of a request's time.
final class RunningClock: Sendable {
    static let shared = RunningClock()

    private struct Reading {
        var real: ContinuousClock.Instant
        var running: ContinuousClock.Instant
    }
    private let reading: Mutex<Reading>
    private let real: @Sendable () -> ContinuousClock.Instant
    private let pause: @Sendable (Duration) async throws -> Void
    private let slice: Duration

    init(real: @escaping @Sendable () -> ContinuousClock.Instant = { ContinuousClock().now },
         pause: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
         slice: Duration = .seconds(1)) {
        self.real = real
        self.pause = pause
        self.slice = slice
        let start = real()
        reading = Mutex(Reading(real: start, running: start))
    }

    func now() -> ContinuousClock.Instant {
        reading.withLock { reading in
            let current = real()
            reading.running = reading.running.advanced(by: min(reading.real.duration(to: current), slice * 2))
            reading.real = current
            return reading.running
        }
    }

    func sleep(until deadline: ContinuousClock.Instant) async throws {
        while true {
            let left = now().duration(to: deadline)
            guard left > .zero else { return }
            try await pause(min(left, slice))
        }
    }

    func sleep(for duration: Duration) async throws {
        try await sleep(until: now().advanced(by: duration))
    }
}
