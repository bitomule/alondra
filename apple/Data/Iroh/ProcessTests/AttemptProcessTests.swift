import AlondraIroh
import AlondraTestSupport
@testable import AlondraTransport
import CryptoKit
import Foundation
import Testing

/// What the Mac receives from a phone whose attempts to connect went unanswered, with the real iroh
/// library on both ends and a network between them that the test opens.
@Suite(.serialized, .temporaryFiles)
struct AttemptProcessTests {
    /// On mobile data the phone made six attempts to connect once, and the ones it had given
    /// up on finished their handshake after the one it kept.
    // spec: phone-connection/connect/given-up-attempt-ends [unit]
    @Test func theMacSeesOnlyTheAttemptThatIsStillWanted() async throws {
        let phone = try await Phone(attemptTimeouts: [.milliseconds(700), .milliseconds(700)])
        defer { phone.stop() }
        await phone.carrier.start()
        try await phone.waitUntil { phone.gate.attempts.count == 3 }
        try await Task.sleep(for: .milliseconds(300))
        let wanted = phone.gate.attempts[2]
        let opened = ContinuousClock.now
        phone.gate.open()
        await phone.connected()
        try await Task.sleep(for: .seconds(4))

        let arrived = Set(phone.gate.seen.filter { $0.at >= opened }.map(\.attempt))
        #expect(arrived.subtracting([wanted]).isEmpty, "an attempt the phone gave up on reached the Mac")
        #expect(phone.gate.delivered == [wanted.port])
        await phone.carrier.shutdown()
    }

    // spec: phone-connection/connect/return-starts-fresh [unit]
    @Test func comingBackConnectsFromANewSocketWithTheSameIdentity() async throws {
        let phone = try await Phone(attemptTimeouts: [.seconds(4)])
        defer { phone.stop() }
        phone.gate.open()
        await phone.carrier.start()
        await phone.connected()
        await phone.carrier.stop()
        let before = Set(phone.gate.attempts.map(\.port))
        let made = phone.gate.attempts.count
        let identity = phone.dialer.endpointID

        await phone.carrier.start()
        await phone.connected()

        let first = try #require(phone.gate.attempts.dropFirst(made).first)
        #expect(!before.contains(first.port), "the first attempt went out on a socket that slept with the app")
        #expect(phone.dialer.endpointID == identity, "the Mac paired this identity and accepted its hello again")
        await phone.carrier.shutdown()
    }
}

private struct Phone {
    let gate: UDPGate
    let carrier: IrohCarrier
    let dialer: IrohEndpointDialer
    private let server: IrohFixtureServer
    private let events: AsyncStream<IrohCarrier.Event>

    init(attemptTimeouts: [Duration]) async throws {
        server = try IrohFixtureServer()
        let ready = try await server.next()
        let socket = try #require(ready.address)
        let endpoint = try #require(ready.endpoint)
        let gate = try UDPGate(to: socket)
        self.gate = gate
        let signing = try P256.Signing.PrivateKey(rawRepresentation: Data(repeating: 33, count: 32))
        let address = try #require(IrohMacAddress(endpointID: endpoint, relay: nil, directAddresses: [gate.address]))
        dialer = IrohEndpointDialer(identity: IrohIdentity(pairingSigning: signing, macID: "mac-1"))
        carrier = IrohCarrier(dialer: dialer, macID: "mac-1", deviceID: "phone-1", signing: signing, address: { address },
                              attemptTimeouts: attemptTimeouts, retryDelays: [.milliseconds(100)])
        let (events, observer) = AsyncStream.makeStream(of: IrohCarrier.Event.self)
        self.events = events
        await carrier.observe { observer.yield($0) }
    }

    func connected() async {
        for await event in events {
            if case .connected = event { return }
        }
    }

    func waitUntil(_ condition: () -> Bool) async throws {
        for _ in 0..<2000 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        Issue.record("the phone never got there")
    }

    func stop() {
        gate.close()
        server.stop()
    }
}
