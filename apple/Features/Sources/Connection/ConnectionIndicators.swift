// implements: phone-connection
import AlondraContract
import Foundation
import SwiftUI

/// Everything a screen says about the connection, derived together from the one connection state
/// and whether the screen has saved data to show, so no two of them can disagree.
public struct ConnectionIndicators: Equatable, Sendable {
    /// The dot next to the Mac's figures.
    public enum Light: Equatable, Sendable { case live, connecting, down }

    /// The line under a screen's title while it shows saved data.
    public enum Line: Equatable, Sendable {
        /// The screen's own summary: its data is live.
        case summary
        case connecting
        /// Confirmed by the Mac at that time, and maybe out of date since.
        case saved(Date, Progress)
        /// The Mac is not answering, over data it confirmed at that time when it is known.
        case savedData(ConnectionProblem, since: Date?)
    }

    public enum Progress: Equatable, Sendable { case connecting, updating }

    /// What a screen with nothing to show puts in its place.
    public enum Cover: Equatable, Sendable {
        /// The screen's own loading or failure: the Mac is answering.
        case none
        case connecting
        case lost(ConnectionProblem)
    }

    /// What a screen with no data yet is waiting for: the Mac, or only its own answer.
    public enum Wait: Equatable, Sendable { case mac, data }

    public let light: Light
    public let line: Line
    public let cover: Cover

    /// `savedSince`: when the Mac last confirmed the data on screen, while it may be out of date.
    public init(_ state: ConnectionState, hasSavedData: Bool, savedSince: Date? = nil) {
        switch state {
        case .connected:
            light = .live
            line = savedSince.flatMap { hasSavedData ? .saved($0, .updating) : nil } ?? .summary
            cover = .none
        case .connecting:
            light = .connecting
            line = hasSavedData ? savedSince.map { .saved($0, .connecting) } ?? .connecting : .summary
            cover = hasSavedData ? .none : .connecting
        case .unreachable(let problem):
            light = .down
            line = hasSavedData ? .savedData(problem, since: savedSince) : .summary
            cover = hasSavedData ? .none : .lost(problem)
        }
    }

    /// A screen that has nothing to show says it connects only while no answer came: once the Mac
    /// answers, what it waits for is its data, whatever the light beside it says.
    public var wait: Wait { light == .live ? .data : .mac }

    /// The screen shows data the Mac has not confirmed, so it must not look current.
    public var showsSavedData: Bool { line != .summary }

    /// The Mac's figures are shown as current only while it answers.
    public var figuresLive: Bool { light == .live }

    /// The line as plain text, for a window's subtitle: `summary` while the data is live.
    public func subtitle(summary: String) -> String {
        switch line {
        case .summary, .saved(_, .updating): summary
        case .connecting, .saved(_, .connecting): String(localized: "Connecting…")
        case .savedData(let problem, _): String(localized: "saved data · \(String(localized: problem.summary))")
        }
    }
}

public extension EnvironmentValues {
    /// Set once, at the root of each scene, from the app's store. Screens read it; none decides it.
    @Entry var connectionState: ConnectionState = .connected(.irohRelay)
    /// Set beside `connectionState`: when the Mac last confirmed what the screens show, while it may be out of date.
    @Entry var savedSince: Date?
}

public extension View {
    /// A screen this device had saved gives its own time while the Mac has not confirmed it; any other
    /// one, that of the whole app.
    func savedSince(_ own: Date?) -> some View {
        transformEnvironment(\.savedSince) { $0 = own ?? $0 }
    }
}
