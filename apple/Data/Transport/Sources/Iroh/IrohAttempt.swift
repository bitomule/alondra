// implements: phone-connection/measurements
import AlondraContract

/// One attempt to open the iroh connection to a Mac, connected or not, and the time of each part.
public struct IrohAttempt: Equatable, Sendable {
    public enum Failure: String, Error, Sendable {
        /// Nobody said where the Mac is, or the relay did not admit this device in time.
        case macNotFound = "mac_not_found"
        case dialTimeout = "dial_timeout"
        case dialFailed = "dial_failed"
        case helloTimeout = "hello_timeout"
        case helloFailed = "hello_failed"
        /// The Mac answered that it does not accept this device.
        case helloRefused = "hello_refused"
        /// Another attempt took its place, or the app left.
        case replaced
    }

    public let failure: Failure?
    public let route: ConnectionRoute?
    public let duration: Duration
    public let spans: [RequestTrace.Span]

    public init(failure: Failure?, route: ConnectionRoute?, duration: Duration, spans: [RequestTrace.Span]) {
        self.failure = failure; self.route = route; self.duration = duration; self.spans = spans
    }

    public var parts: [ScreenPart: Duration] {
        spans.reduce(into: [:]) { $0[$1.part, default: .zero] += $1.start.duration(to: $1.end) }
    }
}
