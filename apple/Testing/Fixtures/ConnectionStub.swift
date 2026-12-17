import AlondraContract
import Foundation

/// What the connection says to a screen under test: the state it is in now, then every change the
/// test makes, so what a screen does when the Mac stops answering is driven without a clock.
final class ConnectionStub: @unchecked Sendable {
    private let lock = NSLock()
    private var current: ConnectionState
    private var continuations: [UUID: AsyncStream<ConnectionState>.Continuation] = [:]

    init(_ state: ConnectionState = .connected(.irohRelay)) { current = state }

    func stream() -> AsyncStream<ConnectionState> {
        let (stream, continuation) = AsyncStream<ConnectionState>.makeStream()
        let id = UUID()
        lock.withLock {
            continuation.yield(current)
            continuations[id] = continuation
        }
        continuation.onTermination = { [weak self] _ in self?.lock.withLock { self?.continuations[id] = nil } }
        return stream
    }

    func set(_ state: ConnectionState) {
        lock.withLock {
            current = state
            for continuation in continuations.values { continuation.yield(state) }
        }
    }
}
