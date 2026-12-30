// implements: phone-connection
// implements: phone-connection/measurements
import AlondraContract
import Foundation

enum ViewObservation {
    /// Subscribes before opening the key so a change between the two cannot be missed, and releases
    /// the key when the consumer stops. The session reads what changed, once for everyone who
    /// observes it; this one reads the key itself only when the session holds nothing for it, which
    /// is also how a key that went away ends the stream. A read that fails for any other reason is
    /// retried on the next event.
    static func stream(session: FeedSession, key: ViewKey) -> AsyncThrowingStream<ViewFetch, any Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                let events = await session.events()
                let lease: ViewLease
                var shown: ViewDocument
                do {
                    if await session.heldDocument(key.rawValue) != nil { session.openings.held(key) }
                    let opened = try await session.open(key.rawValue)
                    guard let document = opened.document else {
                        await session.close(opened.lease)
                        continuation.finish(throwing: ViewsClientError.missingView)
                        return
                    }
                    lease = opened.lease
                    shown = document
                    continuation.yield(.document(document))
                } catch {
                    continuation.finish(throwing: ViewsClientError.shown(error))
                    return
                }
                var failure: (any Error)?
                for await event in events {
                    do {
                        guard let document = try await current(key.rawValue, after: event, in: session),
                              document.version != shown.version || document.dataEpoch != shown.dataEpoch
                                || document.savedAt != shown.savedAt else { continue }
                        shown = document
                        continuation.yield(.document(document))
                    } catch FeedError.missingView {
                        failure = ViewsClientError.missingView
                        break
                    } catch where FeedError.isUnreadable(error) {
                        failure = ViewsClientError.unreadable
                        break
                    } catch is CancellationError {
                        break
                    } catch {
                        continue
                    }
                }
                await session.close(lease)
                continuation.finish(throwing: failure)
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    private static func current(_ key: String, after event: FeedEvent, in session: FeedSession) async throws -> ViewDocument? {
        if let held = await session.heldDocument(key) { return held }
        switch event {
        case .stale(let keys) where !keys.contains(key): return nil
        case .current(let confirmation) where confirmation.versions[key] != nil: return nil
        case .snapshot: return nil
        case .stale, .reset, .current: break
        }
        guard case .document(let document) = try await session.load(key, known: nil, priority: .background) else { return nil }
        return document
    }
}
