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
        case .mac: Set(ScreenPart.allCases).subtracting([.savedRead, .pairings])
        case .memory: [.draw]
        }
    }
}

/// One screen that opened: the time from `start` to its content on screen, and that of each part.
public struct ScreenObservation: Equatable, Sendable {
    public enum Start: Equatable, Sendable {
        case tap
        /// The app opened or came back to the front, and this is the first screen its Mac answered.
        case app
    }

    public var start: Start
    public var screen: String?
    public var source: ScreenSource
    public var route: ConnectionRoute?
    public var duration: Duration
    public var parts: [ScreenPart: Duration]

    public init(start: Start = .tap, screen: String?, source: ScreenSource, route: ConnectionRoute?, duration: Duration,
                parts: [ScreenPart: Duration]) {
        self.start = start; self.screen = screen; self.source = source; self.route = route; self.duration = duration; self.parts = parts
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

    /// What this Mac did since the app opened.
    private struct SinceApp {
        let opened: ContinuousClock.Instant
        var connecting: [RequestTrace.Span] = []
        var screens: [String: Opening] = [:]
    }

    public let now: @Sendable () -> ContinuousClock.Instant
    private let app: AppOpening?
    private let record: @Sendable (ScreenObservation) -> Void
    private let latest = Mutex<Opening?>(nil)
    private let inSight = Mutex<String?>(nil)
    private let sinceApp = Mutex<SinceApp?>(nil)

    public init(now: @escaping @Sendable () -> ContinuousClock.Instant = { ContinuousClock.now }, app: AppOpening? = nil,
                record: @escaping @Sendable (ScreenObservation) -> Void = { _ in }) {
        self.now = now
        self.app = app
        self.record = record
    }

    public func tapped(_ key: ViewKey) {
        let opening = Opening(key: key.rawValue, tapped: now())
        latest.withLock { $0 = opening }
        inSight.withLock { $0 = key.rawValue }
    }

    /// The person looks at something else before the screen they opened has its content.
    public func left() {
        latest.withLock { $0 = nil }
        inSight.withLock { $0 = nil }
    }

    /// The app left the front, and will show the same screen when it is back.
    public func appLeft() {
        latest.withLock { $0 = nil }
    }

    /// An attempt to connect to this Mac ended.
    public func connecting(_ spans: [RequestTrace.Span]) {
        updateSinceApp { $0.connecting += spans }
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
    /// `current` says the Mac answered that the screen is up to date, also without sending it again,
    /// and `redraws` whether what is on screen changes with that.
    func read(_ key: String, _ trace: RequestTrace, brought: Bool, current: Bool, redraws: Bool) {
        let spans = trace.spans, route = trace.route, at = now()
        updateSinceApp { since in
            var opening = since.screens[key] ?? Opening(key: key, tapped: since.opened)
            guard opening.content == nil else { return }
            opening.spans += spans.filter { !Self.connectionParts.contains($0.part) }
            if current { opening.content = Content(source: .mac, route: route, at: at) }
            since.screens[key] = opening
        }
        if current, !redraws, inSight.withLock({ $0 == key }) { endAppOpening(with: key, at: at, drawn: false) }
        update(key) {
            guard $0.content == nil || brought && $0.content?.source == .mac else { return }
            $0.spans += spans
            if brought { $0.content = Content(source: .mac, route: route, at: at) }
        }
    }

    /// The first frame with the content of `key` is done.
    public func drawn(_ key: ViewKey) {
        let end = now()
        endAppOpening(with: key.rawValue, at: end, drawn: true)
        let opening: Opening? = latest.withLock { latest in
            guard let opening = latest, opening.key == key.rawValue else { return nil }
            latest = nil
            return opening
        }
        guard let opening else { return }
        let content = opening.content ?? Content(source: .memory, route: nil, at: opening.tapped)
        var parts = Self.parts(opening.spans.filter { content.source.parts.contains($0.part) }, since: opening.tapped)
        parts[.draw] = content.at.duration(to: end)
        record(ScreenObservation(screen: RequestObservation.screen(of: "/views/\(key.rawValue)"), source: content.source,
                                 route: content.route, duration: opening.tapped.duration(to: end), parts: parts))
    }

    /// Connecting is measured apart from the reads: it may end before the first of them leaves.
    private static let connectionParts: Set<ScreenPart> = [.findMac, .dial, .hello]

    private func endAppOpening(with key: String, at end: ContinuousClock.Instant, drawn: Bool) {
        var since: SinceApp?
        updateSinceApp { since = $0 }
        guard let since, let screen = since.screens[key], let content = screen.content,
              let readingPairings = app?.end(openedAt: since.opened) else { return }
        var parts = Self.parts(readingPairings + since.connecting + screen.spans, since: since.opened)
        if drawn { parts[.draw] = content.at.duration(to: end) }
        record(ScreenObservation(start: .app, screen: RequestObservation.screen(of: "/views/\(key)"), source: content.source,
                                 route: content.route, duration: since.opened.duration(to: end), parts: parts))
    }

    private static func parts(_ spans: [RequestTrace.Span], since opened: ContinuousClock.Instant) -> [ScreenPart: Duration] {
        spans.reduce(into: [:]) { parts, span in
            let start = max(span.start, opened)
            guard span.end >= start else { return }
            parts[span.part, default: .zero] += start.duration(to: span.end)
        }
    }

    private func updateSinceApp(_ change: (inout SinceApp) -> Void) {
        guard let opened = app?.openedAt else { return }
        sinceApp.withLock { since in
            var current = since?.opened == opened ? since! : SinceApp(opened: opened)
            change(&current)
            since = current
        }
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
