// implements: app-resend
import AlondraContract
import AlondraFeed
import Foundation

extension ViewsClient {
    /// Observes one view for as long as the calling effect lives. When the observation fails or ends
    /// (the connection was not ready yet, or dropped), it waits for the Mac to answer or for the app
    /// to retry the connection, and observes again, so a screen that keeps no state of its own never stays empty for good.
    /// A key the Mac no longer serves ends it after `onMissing`.
    func keepObserving(
        _ key: ViewKey,
        onMissing: @Sendable () async -> Void = {},
        onDocument: @Sendable (ViewDocument) async -> Void
    ) async {
        await run(key, onMissing: onMissing) { await onDocument($0); return false }
    }

    /// Like `keepObserving`, for a watcher that is done once `finished` says a document is the one
    /// it waited for: that ends the observation and releases the key.
    func watch(
        _ key: ViewKey,
        onMissing: @Sendable () async -> Void = {},
        until finished: @Sendable (ViewDocument) async -> Bool
    ) async {
        await run(key, onMissing: onMissing, onDocument: finished)
    }

    private func run(
        _ key: ViewKey,
        onMissing: @Sendable () async -> Void,
        onDocument: @Sendable (ViewDocument) async -> Bool
    ) async {
        while !Task.isCancelled {
            do {
                for try await fetch in observe(key) {
                    if case .document(let document) = fetch {
                        if await onDocument(document) { return }
                    }
                }
            } catch ViewsClientError.missingView {
                return await onMissing()
            } catch {}
            guard !Task.isCancelled else { return }
            await waitToRetry()
        }
    }

    /// Returns when the Mac answers or the app retries the connection, or when the connection
    /// comes back. Nothing here tries again on a timer.
    func waitToRetry() async {
        let reconnections = await reconnections()
        let connection = await connection()
        await withTaskGroup(of: Void.self) { group in
            group.addTask {
                for await _ in reconnections { return }
                await Self.untilCancelled()
            }
            group.addTask {
                var answering = true
                for await state in connection {
                    if state.isConnected && !answering { return }
                    answering = state.isConnected
                }
                await Self.untilCancelled()
            }
            await group.next()
            group.cancelAll()
        }
    }

    /// A source that ended says nothing more, so it must not read as a reason to try again.
    private static func untilCancelled() async {
        let never = AsyncStream<Void>.makeStream()
        for await _ in never.stream {}
        _ = never.continuation
    }
}
