// implements: app-resend
import AlondraContract
import Synchronization

/// An answer with text that the Mac did not do, and what it said or why it never got there.
public struct ReturnedAnswer: Equatable, Sendable {
    public enum Ending: Equatable, Sendable {
        case replied(ActionResponse)
        case undelivered(any Error)

        public static func == (left: Self, right: Self) -> Bool {
            switch (left, right) {
            case let (.replied(one), .replied(other)): one == other
            case let (.undelivered(one), .undelivered(other)): String(reflecting: one) == String(reflecting: other)
            default: false
            }
        }
    }

    public let request: ActionRequest
    public let ending: Ending

    public init(request: ActionRequest, ending: Ending) {
        self.request = request
        self.ending = ending
    }
}

/// The answers that came back while no screen followed them, such as those left from an earlier
/// launch. They wait here until a screen listens, so what the person wrote reaches it.
public final class ReturnedAnswers: Sendable {
    private struct State {
        var waiting: [ReturnedAnswer] = []
        var listener: (id: Int, continuation: AsyncStream<ReturnedAnswer>.Continuation)?
        var next = 0
    }
    private let state = Mutex(State())

    public init() {}

    public func stream() -> AsyncStream<ReturnedAnswer> {
        let (stream, continuation) = AsyncStream<ReturnedAnswer>.makeStream()
        let id = state.withLock { state in
            state.next += 1
            state.listener = (state.next, continuation)
            for answer in state.waiting { continuation.yield(answer) }
            state.waiting = []
            return state.next
        }
        continuation.onTermination = { [weak self] _ in
            self?.state.withLock { if $0.listener?.id == id { $0.listener = nil } }
        }
        return stream
    }

    func add(_ answer: ReturnedAnswer) {
        state.withLock { state in
            if let listener = state.listener { listener.continuation.yield(answer) } else { state.waiting.append(answer) }
        }
    }
}
