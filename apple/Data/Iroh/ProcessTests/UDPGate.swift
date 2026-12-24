// implements: phone-connection
import Darwin
import Foundation
import Synchronization

/// A network in front of a Mac's UDP address that swallows every packet until it opens, and says
/// which QUIC connections a device was trying to open through it.
final class UDPGate: Sendable {
    struct Attempt: Hashable, Sendable {
        let port: UInt16
        let connection: Data
    }

    struct Seen: Sendable {
        let at: ContinuousClock.Instant
        let attempt: Attempt
    }

    private struct State {
        var open = false
        var seen: [Seen] = []
        var delivered: Set<UInt16> = []
        var upstreams: [UInt16: (socket: Int32, source: any DispatchSourceRead)] = [:]
    }

    let address: String
    private let front: Int32
    private let target: sockaddr_in
    private let queue = DispatchQueue(label: "udp-gate")
    private let source: any DispatchSourceRead
    private let state = Mutex(State())

    init(to mac: String) throws {
        let parts = mac.split(separator: ":")
        guard parts.count == 2, let port = UInt16(parts[1]) else { throw POSIXError(.EINVAL) }
        target = Self.loopback(port)
        let front = try Self.socket()
        self.front = front
        var bound = sockaddr_in(), length = socklen_t(MemoryLayout<sockaddr_in>.size)
        withUnsafeMutablePointer(to: &bound) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { _ = getsockname(front, $0, &length) }
        }
        address = "127.0.0.1:\(UInt16(bigEndian: bound.sin_port))"
        source = DispatchSource.makeReadSource(fileDescriptor: front, queue: queue)
        source.setEventHandler { [weak self] in self?.fromDevice() }
        source.resume()
    }

    func open() { state.withLock { $0.open = true } }
    var seen: [Seen] { state.withLock { $0.seen } }
    /// The attempts in the order the device began them.
    var attempts: [Attempt] {
        seen.reduce(into: []) { if !$0.contains($1.attempt) { $0.append($1.attempt) } }
    }
    /// The device's sockets any packet of which got through to the Mac.
    var delivered: Set<UInt16> { state.withLock { $0.delivered } }

    func close() {
        source.cancel()
        Darwin.close(front)
        for upstream in state.withLock({ state in defer { state.upstreams.removeAll() }; return Array(state.upstreams.values) }) {
            upstream.source.cancel()
            Darwin.close(upstream.socket)
        }
    }

    private func fromDevice() {
        while let (packet, sender) = Self.receive(front) {
            let port = UInt16(bigEndian: sender.sin_port)
            let open = state.withLock { state in
                if let connection = Self.initialSource(packet) {
                    state.seen.append(Seen(at: .now, attempt: Attempt(port: port, connection: connection)))
                }
                if state.open { state.delivered.insert(port) }
                return state.open
            }
            guard open, let upstream = try? upstream(for: port) else { continue }
            Self.send(packet, on: upstream, to: target)
        }
    }

    private func upstream(for port: UInt16) throws -> Int32 {
        if let known = state.withLock({ $0.upstreams[port]?.socket }) { return known }
        let made = try Self.socket()
        let source = DispatchSource.makeReadSource(fileDescriptor: made, queue: queue)
        source.setEventHandler { [weak self] in
            guard let self else { return }
            while let (packet, _) = Self.receive(made) {
                if state.withLock({ $0.open }) { Self.send(packet, on: front, to: Self.loopback(port)) }
            }
        }
        source.resume()
        state.withLock { $0.upstreams[port] = (made, source) }
        return made
    }

    /// The source connection ID of a QUIC Initial packet, which stays the same for one attempt.
    private static func initialSource(_ packet: Data) -> Data? {
        let bytes = [UInt8](packet)
        guard bytes.count > 7, bytes[0] & 0xF0 == 0xC0 else { return nil }
        let destination = Int(bytes[5])
        guard bytes.count > 6 + destination else { return nil }
        let start = 7 + destination, length = Int(bytes[6 + destination])
        guard bytes.count >= start + length else { return nil }
        return Data(bytes[start..<start + length])
    }

    private static func loopback(_ port: UInt16) -> sockaddr_in {
        var address = sockaddr_in()
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = port.bigEndian
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        return address
    }

    private static func socket() throws -> Int32 {
        let made = Darwin.socket(AF_INET, SOCK_DGRAM, 0)
        guard made >= 0 else { throw POSIXError(.EMFILE) }
        _ = fcntl(made, F_SETFL, O_NONBLOCK)
        var any = loopback(0)
        let bound = withUnsafePointer(to: &any) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(made, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
        }
        guard bound == 0 else { Darwin.close(made); throw POSIXError(.EADDRNOTAVAIL) }
        return made
    }

    private static func receive(_ socket: Int32) -> (Data, sockaddr_in)? {
        var buffer = [UInt8](repeating: 0, count: 65_536), sender = sockaddr_in()
        var length = socklen_t(MemoryLayout<sockaddr_in>.size)
        let count = withUnsafeMutablePointer(to: &sender) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { recvfrom(socket, &buffer, buffer.count, 0, $0, &length) }
        }
        return count > 0 ? (Data(buffer[..<count]), sender) : nil
    }

    private static func send(_ packet: Data, on socket: Int32, to address: sockaddr_in) {
        var address = address
        _ = packet.withUnsafeBytes { bytes in
            withUnsafePointer(to: &address) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    sendto(socket, bytes.baseAddress, bytes.count, 0, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
                }
            }
        }
    }
}
