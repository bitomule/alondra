// implements: app-resend
import Foundation

struct RequestClock: Sendable {
    let now: @Sendable () -> ContinuousClock.Instant
    let waitUntil: @Sendable (ContinuousClock.Instant) async throws -> Void

    static let running = Self(RunningClock.shared)
}

extension RequestClock {
    init(_ clock: RunningClock) {
        self.init(now: { clock.now() }, waitUntil: { try await clock.sleep(until: $0) })
    }
}
