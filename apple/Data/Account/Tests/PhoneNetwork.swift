import AlondraTransport
import Foundation
import Synchronization

/// The network the phone is on, and what of a Mac answers from there.
final class PhoneNetwork: Sendable {
    struct Place: Sendable {
        var relayAnswers = false
        var address: String?

        static let home = Place(relayAnswers: true, address: PairedMac.homeAddress)
        static let homeWithoutRelay = Place(address: PairedMac.homeAddress)
        static let away = Place(relayAnswers: true)
        static let offline = Place()
    }

    private let macs: [String: PairedMac]
    private let state: Mutex<(place: Place, dials: [IrohMacAddress])>
    private let links = Mutex<[PhoneLink]>([])

    init(_ macs: [PairedMac], at place: Place = .home) {
        self.macs = Dictionary(uniqueKeysWithValues: macs.map { ($0.endpointID, $0) })
        state = Mutex((place, []))
    }

    var dials: [IrohMacAddress] { state.withLock { $0.dials } }

    var openConnections: Int { links.withLock { $0.count { !$0.isClosed } } }

    func move(to place: Place) { state.withLock { $0 = (place, []) } }

    func endpoint(_ identity: IrohIdentity) -> any IrohDialer { PhoneEndpoint(endpointID: identity.endpointID, network: self) }

    fileprivate func dial(_ address: IrohMacAddress) throws -> any IrohLink {
        let place = state.withLock { state in
            state.dials.append(address)
            return state.place
        }
        let direct = place.address.map(address.directAddresses.contains) ?? false
        guard let mac = macs[address.endpointID], direct || (place.relayAnswers && address.relay != nil) else { throw IrohLinkError.notSent }
        let link = PhoneLink(to: mac, path: place.address == nil ? .relay : .direct)
        links.withLock { $0.append(link) }
        return link
    }
}

private struct PhoneEndpoint: IrohDialer {
    let endpointID: Data
    let network: PhoneNetwork

    func dial(_ mac: IrohMacAddress) async throws -> any IrohLink { try network.dial(mac) }
    func renew() {}
    func shutdown() async {}
}

private final class PhoneLink: IrohLink {
    private struct State {
        var greeted = false
        var closed = false
        var watchers: [AsyncStream<IrohPath>.Continuation] = []
    }

    private let mac: PairedMac
    private let taken: IrohPath
    private let state = Mutex(State())

    init(to mac: PairedMac, path: IrohPath) {
        self.mac = mac
        taken = path
    }

    func exchange(_ request: Data, answerLimit: Int) async throws -> Data {
        guard !isClosed else { throw IrohLinkError.notSent }
        let greeting = state.withLock { state in
            defer { state.greeted = true }
            return !state.greeted
        }
        if greeting { return Data(#"{"ok":true}"#.utf8) }
        let answer = try await mac.answer(request)
        guard !isClosed else { throw IrohLinkError.noAnswer }
        return answer
    }

    func path() -> IrohPath { taken }

    func pathChanges() -> AsyncStream<IrohPath> {
        AsyncStream { continuation in
            let closed = state.withLock { state in
                if !state.closed { state.watchers.append(continuation) }
                return state.closed
            }
            if closed { continuation.finish() }
        }
    }

    var isClosed: Bool { state.withLock { $0.closed } }

    func close() async {
        let watchers = state.withLock { state in
            state.closed = true
            defer { state.watchers = [] }
            return state.watchers
        }
        watchers.forEach { $0.finish() }
        await mac.letGo()
    }
}
