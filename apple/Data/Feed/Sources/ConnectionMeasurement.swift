// implements: phone-connection/measurements
import AlondraContract
import AlondraTransport
import CryptoKit
import Foundation

/// One request from this device to a Mac, as measured where it ends: which path answered, how
/// long it took, on which network, and how it ended. Holds nothing that names the person, their
/// network or their work: no ids, addresses, bodies or server text.
public struct ConnectionMeasurement: Codable, Equatable, Sendable {
    public enum Outcome: String, Codable, Sendable {
        /// The Mac answered with a success.
        case ok
        /// The Mac answered with an error status of its own.
        case macError = "mac_error"
        /// The request went out and no answer from the Mac came back.
        case unanswered
        case failed
        case cancelled
    }

    public var at: Date
    /// The first 6 hex characters of the SHA-256 of the Mac's ID, or `this-mac`, or `unread`
    /// when this device could not read which Macs it knows.
    public var mac: String
    public var operation: String
    public var method: String
    /// The first segment of the request's path, such as `changes` or `views`.
    public var kind: String
    public var route: ConnectionRoute?
    public var ms: Int
    public var network: String
    public var radio: String?
    public var outcome: Outcome
    public var status: Int?
    public var error: String?
    /// The screen whose view or action this request carried.
    public var screen: String?
    /// The error code the Mac refused the request with.
    public var reason: String?
    /// Where the content of a screen that opened came from.
    public var source: ScreenSource?
    /// The milliseconds each part of opening a screen took; a part that did not happen is absent.
    public var parts: [ScreenPart: Int]?

    public init(at: Date, mac: String, operation: String, method: String, kind: String, route: ConnectionRoute?, ms: Int,
                network: String, radio: String? = nil, outcome: Outcome, status: Int? = nil, error: String? = nil,
                screen: String? = nil, reason: String? = nil, source: ScreenSource? = nil, parts: [ScreenPart: Int]? = nil) {
        self.at = at; self.mac = mac; self.operation = operation; self.method = method; self.kind = kind
        self.route = route; self.ms = ms; self.network = network; self.radio = radio
        self.outcome = outcome; self.status = status; self.error = error
        self.screen = screen; self.reason = reason; self.source = source; self.parts = parts
    }

    /// The `kind` of the time from coming to the foreground to a live iroh connection.
    public static let connectKind = "connect"
    /// The `kind` of the time a request made in the background waited for its iroh connection.
    public static let backgroundConnectKind = "connect_background"

    /// The `kind` of one attempt to connect, whether it connected or not.
    public static let attemptKind = "connect_attempt"

    /// The `kind` of the time from opening the app, or coming back to it, to the first screen its
    /// Mac answered after that.
    public static let appOpeningKind = "app_open"

    /// The `kind` of the time from opening a screen to its content on it.
    public static let screenKind = "screen"

    /// How long the iroh connection took to open after the app came to the foreground, or in the
    /// background after a request asked for it.
    public static func connected(after duration: Duration, route: ConnectionRoute?, at: Date, mac: String,
                                 network: NetworkSnapshot, inBackground: Bool = false) -> Self {
        let kind = inBackground ? backgroundConnectKind : connectKind
        return Self(at: at, mac: mac, operation: kind, method: "IROH", kind: kind, route: route,
                    ms: duration.wholeMilliseconds, network: network.interface,
                    radio: network.radio, outcome: .ok)
    }

    public static func attempted(_ attempt: IrohAttempt, at: Date, mac: String, network: NetworkSnapshot) -> Self {
        let outcome: Outcome = switch attempt.failure {
        case nil: .ok
        case .replaced: .cancelled
        default: .failed
        }
        return Self(at: at, mac: mac, operation: attemptKind, method: "IROH", kind: attemptKind, route: attempt.route,
                    ms: attempt.duration.wholeMilliseconds, network: network.interface, radio: network.radio, outcome: outcome,
                    error: attempt.failure?.rawValue, parts: attempt.parts.mapValues(\.wholeMilliseconds))
    }

    /// An attempt that ended before it began: this device could not read which Macs it is paired with.
    public static func pairingsUnread(_ error: String, after duration: Duration, at: Date, network: NetworkSnapshot) -> Self {
        Self(at: at, mac: "unread", operation: attemptKind, method: "IROH", kind: attemptKind, route: nil,
             ms: duration.wholeMilliseconds, network: network.interface, radio: network.radio, outcome: .failed, error: error,
             parts: [.pairings: duration.wholeMilliseconds])
    }

    /// The Mac a measurement belongs to, short enough to tell Macs apart and nothing more.
    public static func macReference(_ macID: String?) -> String {
        guard let macID else { return "this-mac" }
        return SHA256.hash(data: Data(macID.utf8)).map { String(format: "%02x", $0) }.joined().prefix(6).description
    }
}

public extension ConnectionMeasurement {
    init(_ observation: RequestObservation, at: Date, mac: String, network: NetworkSnapshot) {
        self.init(at: at, mac: mac, operation: observation.operation, method: observation.method, kind: observation.kind,
                  route: observation.route, ms: observation.duration.wholeMilliseconds,
                  network: network.interface, radio: network.radio, outcome: observation.outcome,
                  status: observation.status, error: observation.error, screen: observation.screen,
                  reason: observation.reason)
    }

    init(_ opened: ScreenObservation, at: Date, mac: String, network: NetworkSnapshot) {
        let kind = switch opened.start {
        case .tap: Self.screenKind
        case .app: Self.appOpeningKind
        }
        self.init(at: at, mac: mac, operation: "open", method: "SCREEN", kind: kind, route: opened.route,
                  ms: opened.duration.wholeMilliseconds, network: network.interface, radio: network.radio, outcome: .ok,
                  screen: opened.screen, source: opened.source, parts: opened.parts.mapValues(\.wholeMilliseconds))
    }

    /// The network a request ran on: `wifi`, `cellular`, `wired`, `other` or `offline`, and on
    /// iPhone the radio technology such as `NR` or `LTE`.
    struct NetworkSnapshot: Equatable, Sendable {
        public var interface: String
        public var radio: String?
        public init(interface: String, radio: String? = nil) {
            self.interface = interface
            self.radio = radio
        }
    }
}

private extension Duration {
    var wholeMilliseconds: Int {
        let (seconds, attoseconds) = components
        return Int(seconds * 1000 + attoseconds / 1_000_000_000_000_000)
    }
}
