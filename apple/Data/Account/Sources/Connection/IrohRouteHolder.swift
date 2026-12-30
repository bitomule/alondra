// implements: phone-connection/launch
import AlondraTransport
import Foundation
import Synchronization

/// Where this connection knows the Mac's iroh endpoint to be: what the pairing saved, then whatever
/// the relay and the Mac's sealed `/routes` say.
final class IrohRouteHolder: Sendable {
    private struct Known {
        var endpoint: String?
        var route: IrohRoute
        /// Addresses the Mac gave that wait for a sign that this device may use the local network.
        var offered: [String] = []
        var mayDialLocally = false

        mutating func settle() {
            guard mayDialLocally, !offered.isEmpty else { return }
            route.learn(offered)
            offered = []
        }
    }

    private let known: Mutex<Known>

    init(endpoint: String?, route: IrohRoute?) {
        known = Mutex(Known(endpoint: endpoint, route: route ?? IrohRoute()))
    }

    var endpoint: String? { known.withLock { $0.endpoint } }

    var route: IrohRoute { known.withLock { $0.route } }

    /// Both ways at once, so the ones that do not answer from here delay nothing. Nil until a relay
    /// admitted this device: before, only the lookup makes the relay a way in.
    var address: IrohMacAddress? {
        known.withLock { known in
            guard let endpoint = known.endpoint, let relay = known.route.relay else { return nil }
            return IrohMacAddress(endpointID: endpoint, relay: relay, directAddresses: known.route.addresses)
        }
    }

    func learn(endpoint: String) {
        known.withLock { known in
            if known.endpoint != nil, known.endpoint != endpoint { known.route = IrohRoute(); known.offered = [] }
            known.endpoint = endpoint
        }
    }

    func learn(addresses: [String]) { known.withLock { $0.offered = addresses; $0.settle() } }

    func admitted(by relay: URL?) { known.withLock { if let relay { $0.route.relay = relay } } }

    /// Local Network access is allowed, or iroh already talks to the Mac without the relay: dialing its
    /// addresses at the next start asks the person for nothing new.
    func allowLocalDials() { known.withLock { $0.mayDialLocally = true; $0.settle() } }
}
