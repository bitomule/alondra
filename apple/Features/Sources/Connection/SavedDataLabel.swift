// implements: phone-connection
import AlondraContract
import Foundation
import SwiftUI

/// The way out a screen showing saved data offers: try again now, or open Local Network settings.
public struct ConnectionRecovery {
    public let retry: () -> Void
    public let localNetworkSettings: (() -> Void)?

    public init(retry: @escaping () -> Void, localNetworkSettings: (() -> Void)?) {
        self.retry = retry
        self.localNetworkSettings = localNetworkSettings
    }
}

public extension EnvironmentValues {
    @Entry var connectionRecovery: ConnectionRecovery?
}

/// «Saved 8:44 · <why>» over a snapshot the Mac is not refreshing. Tapping it shows the whole
/// problem and what to do; the app keeps retrying on its own meanwhile.
public struct SavedDataLabel: View {
    let problem: ConnectionProblem
    let since: Date?
    @Environment(\.calendar) private var calendar
    @Environment(\.connectionRecovery) private var recovery
    @State private var showsProblem = false

    public init(problem: ConnectionProblem, since: Date? = nil) {
        self.problem = problem
        self.since = since
    }

    private var label: some View {
        Label {
            if let since {
                Text("Saved \(since, format: .saved(since, in: calendar)) · \(Text(problem.summary))")
            } else {
                Text("saved data · \(Text(problem.summary))")
            }
        } icon: {
            Image(systemName: problem.systemImage)
        }
    }

    public var body: some View {
        Group {
            if recovery == nil {
                label
            } else {
                Button { showsProblem = true } label: { label }
                    .buttonStyle(.plain)
            }
        }
        .accessibilityIdentifier("connection.savedData")
        .sheet(isPresented: $showsProblem) {
            if let recovery {
                ConnectionLostView(problem: problem, retry: {
                    showsProblem = false
                    recovery.retry()
                }, localNetworkSettings: recovery.localNetworkSettings)
                .presentationDetents([.medium])
            }
        }
    }
}

/// «Saved 8:44 · connecting…» over data the Mac has not confirmed since then.
struct SavedSinceLabel: View {
    let since: Date
    let progress: ConnectionIndicators.Progress
    @Environment(\.calendar) private var calendar

    var body: some View {
        Label {
            switch progress {
            case .connecting: Text("Saved \(since, format: .saved(since, in: calendar)) · connecting…")
            case .updating: Text("Saved \(since, format: .saved(since, in: calendar)) · updating…")
            }
        } icon: {
            Image(systemName: "arrow.trianglehead.2.clockwise")
        }
    }
}

private extension FormatStyle where Self == Date.FormatStyle {
    /// The time alone for today, with its day for any other.
    static func saved(_ since: Date, in calendar: Calendar) -> Self {
        calendar.isDateInToday(since)
            ? Date.FormatStyle(date: .omitted, time: .shortened)
            : Date.FormatStyle.dateTime.day().month(.abbreviated).hour().minute()
    }
}

/// The line under a screen's title: its own summary while the Mac answers, otherwise what the
/// connection state says about the saved data on screen.
public struct ConnectionLine<Summary: View>: View {
    let line: ConnectionIndicators.Line
    let alert: AnyShapeStyle
    let summary: Summary

    public init(_ line: ConnectionIndicators.Line, alert: some ShapeStyle = .orange, @ViewBuilder summary: () -> Summary) {
        self.line = line
        self.alert = AnyShapeStyle(alert)
        self.summary = summary()
    }

    public var body: some View {
        switch line {
        case .summary:
            summary
        case .connecting:
            Label("Connecting…", systemImage: "arrow.trianglehead.2.clockwise")
                .foregroundStyle(.secondary)
                .accessibilityIdentifier("connection.connecting")
        case let .saved(since, progress):
            SavedSinceLabel(since: since, progress: progress)
                .foregroundStyle(.secondary)
                .accessibilityIdentifier(progress == .connecting ? "connection.connecting" : "connection.updating")
        case let .savedData(problem, since):
            SavedDataLabel(problem: problem, since: since).foregroundStyle(alert)
        }
    }
}
