// implements: phone-connection
import AlondraTransport
import Foundation
import IrohLib
import Synchronization

/// This device's iroh endpoint for one paired Mac. It binds once, when the pairing's connection
/// is made, so coming back to the foreground only has to connect.
public final class IrohEndpointDialer: IrohDialer {
    public let endpointID: Data
    private let secretKey: Data
    private let bound: Mutex<Bound>

    /// An endpoint and the relays it was told about, together so a dial on a replaced endpoint
    /// never speaks for the new one.
    private final class Bound: Sendable {
        let endpoint: Task<IrohLib.Endpoint, any Error>
        let relays = Mutex<Set<String>>([])

        init(_ secretKey: Data) {
            endpoint = Task {
                try await IrohLib.Endpoint.bind(options: EndpointOptions(preset: presetMinimal(), secretKey: secretKey,
                    relayMode: RelayMode.custom(map: RelayMap.empty())))
            }
        }

        func close() async {
            guard let endpoint = try? await endpoint.value else { return }
            try? await endpoint.close()
        }
    }

    static let alpn = Data("alondra/1".utf8)
    /// iroh-relay's QUIC address discovery port.
    static let relayQuicPort: UInt16 = 7842

    public init(identity: IrohIdentity) {
        endpointID = identity.endpointID
        secretKey = identity.secretKey
        bound = Mutex(Bound(identity.secretKey))
    }

    public func dial(_ mac: IrohMacAddress) async throws -> any IrohLink {
        let bound = bound.withLock { $0 }
        let endpoint = try await bound.endpoint.value
        let relay = mac.relay?.absoluteString
        if let relay, bound.relays.withLock({ $0.insert(relay).inserted }) {
            try await endpoint.insertRelay(config: RelayConfig(url: relay, quicPort: Self.relayQuicPort))
        }
        let address = EndpointAddr(id: try EndpointId.fromString(s: mac.endpointID), relayUrl: relay,
                                   addresses: mac.directAddresses)
        return IrohConnectionLink(try await endpoint.connect(addr: address, alpn: Self.alpn))
    }

    /// iroh 1.1's bindings can neither cancel a dial nor be told the network changed, so a new
    /// endpoint binds and the old one closes with whatever it was still doing.
    public func renew() {
        let fresh = Bound(secretKey)
        let old = bound.withLock { current in
            defer { current = fresh }
            return current
        }
        Task { await old.close() }
    }

    public func shutdown() async {
        let current = bound.withLock { $0 }
        current.endpoint.cancel()
        await current.close()
    }
}
