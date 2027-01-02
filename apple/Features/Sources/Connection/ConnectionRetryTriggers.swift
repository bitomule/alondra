// implements: phone-connection/launch
// implements: phone-connection/connect
import SwiftUI

public extension View {
    /// Calls `retry` when the network comes back, on every `hints` (another network, a push) and
    /// when the app returns to the foreground, so nobody waits out a backoff that no longer applies.
    /// `openingCounts` is for what the app could not start: iOS may have started it in the background
    /// with the phone locked, so the first time it comes to the foreground is another chance.
    func retriesConnection(openingCounts: Bool = false,
                           networkChanges: @escaping @Sendable () -> AsyncStream<Bool>,
                           hints: @escaping @Sendable () -> AsyncStream<Void> = { AsyncStream { _ in } },
                           retry: @escaping @MainActor () -> Void) -> some View {
        modifier(ConnectionRetryTriggers(networkChanges: networkChanges, hints: hints, retry: retry, openingCounts: openingCounts))
    }
}

private struct ConnectionRetryTriggers: ViewModifier {
    let networkChanges: @Sendable () -> AsyncStream<Bool>
    let hints: @Sendable () -> AsyncStream<Void>
    let retry: @MainActor () -> Void
    let openingCounts: Bool
    @Environment(\.scenePhase) private var phase
    @State private var returns = ForegroundReturns()

    func body(content: Content) -> some View {
        content
            .task {
                var wasOnline = true
                for await online in networkChanges() {
                    if online && !wasOnline { retry() }
                    wasOnline = online
                }
            }
            .task {
                for await _ in hints() { retry() }
            }
            .onChange(of: phase) { old, new in
                if openingCounts ? new == .active : returns.isBack(from: old, to: new) { retry() }
            }
    }
}
