// implements: phone-connection/measurements
import AlondraContract
import Foundation
import Synchronization

/// One part of the wait for a screen, in the order they happen.
public enum ScreenPart: String, Codable, CodingKeyRepresentable, CaseIterable, Sendable {
    /// Reading what this device had saved of the screen.
    case savedRead = "saved_read"
    /// Reading which Macs this device is paired with.
    case pairings = "read_pairings"
    /// Learning the Mac's address and letting the relay know this device.
    case findMac = "find_mac"
    case dial
    case hello
    /// From handing the request to the connection to the first bytes of the answer: the way there,
    /// the Mac's own work and the way back.
    case firstByte = "first_byte"
    case download
    /// Opening the seal of the answer.
    case open
    case decode
    /// From having the content to the first frame that shows it.
    case draw
}

/// When each part of one read from the Mac started and ended. Whoever does a part finds the trace
/// of the read it works for in `current`; a read nobody measures has none.
public final class RequestTrace: Sendable {
    public struct Span: Equatable, Sendable {
        public let part: ScreenPart
        public let start: ContinuousClock.Instant
        public let end: ContinuousClock.Instant

        public init(part: ScreenPart, start: ContinuousClock.Instant, end: ContinuousClock.Instant) {
            self.part = part; self.start = start; self.end = end
        }
    }

    @TaskLocal public static var current: RequestTrace?

    public let now: @Sendable () -> ContinuousClock.Instant
    private let recorded = Mutex<[Span]>([])
    private let answeredBy = Mutex<ConnectionRoute?>(nil)

    public init(now: @escaping @Sendable () -> ContinuousClock.Instant = { ContinuousClock.now }) {
        self.now = now
    }

    public var spans: [Span] { recorded.withLock { $0 } }

    /// The path the answer came by.
    public var route: ConnectionRoute? {
        get { answeredBy.withLock { $0 } }
        set { answeredBy.withLock { $0 = newValue } }
    }

    public func add(_ part: ScreenPart, from start: ContinuousClock.Instant, to end: ContinuousClock.Instant) {
        add([Span(part: part, start: start, end: end)])
    }

    func add(_ spans: [Span]) {
        recorded.withLock { $0 += spans }
    }

    public static func measure<Value>(_ part: ScreenPart, _ body: () throws -> Value) rethrows -> Value {
        guard let trace = current else { return try body() }
        let start = trace.now()
        defer { trace.add(part, from: start, to: trace.now()) }
        return try body()
    }

    /// Times an HTTP request whose transport tells afterwards how long its answer took to arrive.
    static func exchange(_ send: () async throws -> HTTPReply) async throws -> HTTPReply {
        guard let trace = current else { return try await send() }
        let sent = trace.now()
        do {
            let reply = try await send()
            let ended = trace.now()
            let arrived = max(sent, ended.advanced(by: .zero - (reply.download ?? .zero)))
            trace.add(.firstByte, from: sent, to: arrived)
            trace.add(.download, from: arrived, to: ended)
            return reply
        } catch {
            trace.add(.firstByte, from: sent, to: trace.now())
            throw error
        }
    }

    /// Reads an answer in two goes, to tell when its first bytes arrived. `first` returns as soon as
    /// there are any, `rest` once the answer ends.
    public func receive(since sent: ContinuousClock.Instant, first: @Sendable () async throws -> Data,
                        rest: @Sendable (_ alreadyRead: Int) async throws -> Data) async throws -> Data {
        var answer: Data
        do { answer = try await first() } catch {
            add(.firstByte, from: sent, to: now())
            throw error
        }
        let arrived = now()
        add(.firstByte, from: sent, to: arrived)
        answer.append(try await rest(answer.count))
        add(.download, from: arrived, to: now())
        return answer
    }
}
