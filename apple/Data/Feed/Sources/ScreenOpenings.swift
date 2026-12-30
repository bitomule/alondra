// implements: phone-connection/measurements
import AlondraContract
import AlondraTransport
import ComposableArchitecture
import Foundation
import Synchronization

/// Where the first content of a screen came from, and the parts its time has then.
public enum ScreenSource: String, Codable, Sendable {
    /// What this device had saved from an earlier time.
    case saved
    case mac
    /// A view the app already held, read for another screen.
    case memory

    var parts: Set<ScreenPart> {
        switch self {
        case .saved: [.savedRead, .draw]
        case .mac: Set(ScreenPart.allCases).subtracting([.savedRead])
        case .memory: [.draw]
        }
    }
}

/// One screen that opened: the time from the tap to its content on screen, and that of each part.
public struct ScreenObservation: Equatable, Sendable {
    public var screen: String?
    public var source: ScreenSource
    public var route: ConnectionRoute?
    public var duration: Duration
    public var parts: [ScreenPart: Duration]

    public init(screen: String?, source: ScreenSource, route: ConnectionRoute?, duration: Duration, parts: [ScreenPart: Duration]) {
        self.screen = screen; self.source = source; self.route = route; self.duration = duration; self.parts = parts
    }
}

/// Follows the screen the person opened last until its content is on screen. Opening another one
/// first leaves the earlier one unmeasured, since nobody saw it.
public final class ScreenOpenings: Sendable {
    private struct Opening {
        let key: String
        let tapped: ContinuousClock.Instant
        var spans: [RequestTrace.Span] = []
        var content: Content?
    }
    private struct Content {
        let source: ScreenSource
        let route: ConnectionRoute?
        let at: ContinuousClock.Instant
    }

    public let now: @Sendable () -> ContinuousClock.Instant
    private let record: @Sendable (ScreenObservation) -> Void
    private let latest = Mutex<Opening?>(nil)

    public init(now: @escaping @Sendable () -> ContinuousClock.Instant = { ContinuousClock.now },
                record: @escaping @Sendable (ScreenObservation) -> Void = { _ in }) {
        self.now = now
        self.record = record
    }

    public func tapped(_ key: ViewKey) {
        let opening = Opening(key: key.rawValue, tapped: now())
        latest.withLock { $0 = opening }
    }

    /// The person looks at something else before the screen they opened has its content.
    public func left() {
        latest.withLock { $0 = nil }
    }

    /// The screen has what this device had saved of it, read since `start`.
    public func readSaved(_ key: ViewKey, since start: ContinuousClock.Instant) {
        let end = now()
        update(key.rawValue) {
            $0.spans.append(RequestTrace.Span(part: .savedRead, start: start, end: end))
            $0.content = $0.content ?? Content(source: .saved, route: nil, at: end)
        }
    }

    func held(_ key: ViewKey) {
        let at = now()
        update(key.rawValue) { $0.content = $0.content ?? Content(source: .memory, route: nil, at: at) }
    }

    /// A read of `key` from the Mac ended; without its content when it failed. One that ends before
    /// the screen is drawn is part of the wait, though an earlier one already brought the content.
    func read(_ key: String, _ trace: RequestTrace, brought: Bool) {
        let spans = trace.spans, route = trace.route, at = now()
        update(key) {
            guard $0.content == nil || brought && $0.content?.source == .mac else { return }
            $0.spans += spans
            if brought { $0.content = Content(source: .mac, route: route, at: at) }
        }
    }

    /// The first frame with the content of `key` is done.
    public func drawn(_ key: ViewKey) {
        let end = now()
        let opening: Opening? = latest.withLock { latest in
            guard let opening = latest, opening.key == key.rawValue else { return nil }
            latest = nil
            return opening
        }
        guard let opening else { return }
        let content = opening.content ?? Content(source: .memory, route: nil, at: opening.tapped)
        var parts: [ScreenPart: Duration] = [.draw: content.at.duration(to: end)]
        for span in opening.spans where content.source.parts.contains(span.part) {
            let start = max(span.start, opening.tapped)
            guard span.end >= start else { continue }
            parts[span.part, default: .zero] += start.duration(to: span.end)
        }
        record(ScreenObservation(screen: RequestObservation.screen(of: "/views/\(key.rawValue)"), source: content.source,
                                 route: content.route, duration: opening.tapped.duration(to: end), parts: parts))
    }

    private func update(_ key: String, _ change: (inout Opening) -> Void) {
        latest.withLock { latest in
            guard var opening = latest, opening.key == key else { return }
            change(&opening)
            latest = opening
        }
    }
}

private enum ScreenOpeningsKey: DependencyKey {
    static let liveValue = ScreenOpenings()
    static let testValue = ScreenOpenings()
}

public extension DependencyValues {
    /// The one of the session the screens read from.
    var screenOpenings: ScreenOpenings {
        get { self[ScreenOpeningsKey.self] }
        set { self[ScreenOpeningsKey.self] = newValue }
    }
}
