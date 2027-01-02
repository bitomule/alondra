// implements: phone-connection/ahead
import Foundation
import Network

/// What requests leave on now, and what the person pays or asked to spare there.
public struct NetworkUse: Equatable, Sendable {
    public var interface: String
    /// Mobile data, or the hotspot of another phone.
    public var isExpensive: Bool
    /// Low Data Mode is on for this network.
    public var isConstrained: Bool

    public init(interface: String, isExpensive: Bool = false, isConstrained: Bool = false) {
        self.interface = interface; self.isExpensive = isExpensive; self.isConstrained = isConstrained
    }

    /// Whether screens nobody opened yet can be asked for.
    public func allowsAskingAhead(lowPower: Bool) -> Bool {
        interface == "wifi" && !isExpensive && !isConstrained && !lowPower
    }
}

/// Whether this device has a usable network path. Relay reads turn a dead network into an
/// unanswered request, so the path is what tells "no internet" apart from "your Mac is off".
public final class NetworkReachability: @unchecked Sendable {
    public static let shared = NetworkReachability()

    private let monitor = NWPathMonitor()
    private let lock = NSLock()
    private var online = true
    private var network = ""
    private var currentUse = NetworkUse(interface: "other")
    private var listeners: [UUID: AsyncStream<Bool>.Continuation] = [:]
    private var hintListeners: [UUID: AsyncStream<Void>.Continuation] = [:]
    private var moveListeners: [UUID: AsyncStream<Void>.Continuation] = [:]

    private init() {
        monitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            let signature = Self.signature(of: path)
            let use = NetworkUse(interface: Self.interface(of: path), isExpensive: path.isExpensive, isConstrained: path.isConstrained)
            let (moved, back) = lock.withLock {
                defer { network = signature; currentUse = use }
                let satisfied = path.status == .satisfied
                return (online && satisfied && !network.isEmpty && network != signature, !online && satisfied)
            }
            update(path.status == .satisfied)
            if moved { hint() }
            if moved || back { yieldMove() }
        }
        monitor.start(queue: DispatchQueue(label: "alondra.network-reachability"))
    }

    public var isOffline: Bool { lock.withLock { !online } }

    /// Which network this is: its interfaces and gateways. Joining another Wi-Fi changes it, so
    /// an address learned on one network is proved again before it is believed on the next.
    public var signature: String { lock.withLock { network } }

    /// The kind of network requests leave on now: `wifi`, `cellular`, `wired`, `other` or `offline`.
    public var interfaceKind: String { use.interface }

    public var use: NetworkUse { lock.withLock { currentUse } }

    private static func interface(of path: NWPath) -> String {
        guard path.status == .satisfied else { return "offline" }
        if path.usesInterfaceType(.wifi) { return "wifi" }
        if path.usesInterfaceType(.cellular) { return "cellular" }
        if path.usesInterfaceType(.wiredEthernet) { return "wired" }
        return "other"
    }

    private static func signature(of path: NWPath) -> String {
        let interfaces = path.availableInterfaces.map { "\($0.type)/\($0.name)" }
        let gateways = path.gateways.map { "\($0)" }
        return (interfaces.sorted() + gateways.sorted()).joined(separator: ",")
    }

    /// Yields the current state, then every change.
    public func changes() -> AsyncStream<Bool> {
        let id = UUID()
        let (stream, continuation) = AsyncStream<Bool>.makeStream(bufferingPolicy: .bufferingNewest(1))
        let current = lock.withLock {
            listeners[id] = continuation
            return online
        }
        continuation.yield(current)
        continuation.onTermination = { [weak self] _ in self?.lock.withLock { _ = self?.listeners.removeValue(forKey: id) } }
        return stream
    }

    /// Yields when this device moves to another network while online, and on every `hint()`:
    /// signs that a connection that failed may work now.
    public func retryHints() -> AsyncStream<Void> {
        let id = UUID()
        let (stream, continuation) = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
        lock.withLock { hintListeners[id] = continuation }
        continuation.onTermination = { [weak self] _ in self?.lock.withLock { _ = self?.hintListeners.removeValue(forKey: id) } }
        return stream
    }

    /// Yields when this device leaves one network for another, or comes back online: a live
    /// connection made on the old network should be made again on this one.
    public func moves() -> AsyncStream<Void> {
        let id = UUID()
        let (stream, continuation) = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
        lock.withLock { moveListeners[id] = continuation }
        continuation.onTermination = { [weak self] _ in self?.lock.withLock { _ = self?.moveListeners.removeValue(forKey: id) } }
        return stream
    }

    private func yieldMove() {
        for target in lock.withLock({ Array(moveListeners.values) }) { target.yield() }
    }

    /// Every `name` the system posts is a `hint()`, such as the phone being unlocked.
    public func hint(on name: Notification.Name) {
        NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { [weak self] _ in self?.hint() }
    }

    /// Something reached this device from outside, such as a push.
    public func hint() {
        for target in lock.withLock({ Array(hintListeners.values) }) { target.yield() }
    }

    private func update(_ satisfied: Bool) {
        let targets: [AsyncStream<Bool>.Continuation] = lock.withLock {
            guard online != satisfied else { return [] }
            online = satisfied
            return Array(listeners.values)
        }
        for target in targets { target.yield(satisfied) }
    }
}
