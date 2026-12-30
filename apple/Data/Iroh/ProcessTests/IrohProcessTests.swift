import AlondraIroh
import AlondraTestSupport
@testable import AlondraTransport
import CryptoKit
import Foundation
import Testing

/// The Swift client against the real daemon: the hello, the stream framing and the sealed answers
/// are the ones `docs/iroh-protocol.md` describes, not a copy of them in a fake.
@Suite(.serialized, .temporaryFiles)
struct IrohProcessTests {
    private static let macSigning = try! P256.Signing.PrivateKey(rawRepresentation: Data(repeating: 1, count: 32))
    private static let macAgreement = try! P256.KeyAgreement.PrivateKey(rawRepresentation: Data(repeating: 2, count: 32))

    /// On a Mac whose route goes through Wi-Fi, iroh asks Core WLAN for the Wi-Fi interface: without
    /// that framework the class is missing, iroh's network watch panics and the endpoint never opens.
    @Test func theWiFiClassIrohAsksForOnTheMacIsThere() {
        #expect(NSClassFromString("CWWiFiClient") != nil)
    }

    @Test func aPairedDeviceGetsSealedAnswersAndARepeatedActionRunsOnce() async throws {
        let server = try IrohFixtureServer()
        defer { server.stop() }
        let ready = try await server.next()
        let (session, carrier, connection) = try await Self.session(deviceID: "phone-1", seed: 33, ready: ready)
        await carrier.start()
        await connection.established()

        let clock = ContinuousClock()
        let started = clock.now
        let read = try APIRequest(endpoint: Endpoint<Data>.data(.get, path: ["capabilities"]), operationID: "read")
        guard case let .completed(status, _) = try await session.perform(read) else { Issue.record("no answer"); return }
        #expect(status == 200)
        #expect(await carrier.route == .direct)
        var rounds: [Duration] = []
        for _ in 0..<10 {
            let round = clock.now
            _ = try await session.perform(read)
            rounds.append(round.duration(to: clock.now))
        }
        print("iroh loopback: first answer \(started.duration(to: clock.now)), median round trip \(rounds.sorted()[5])")

        let body = try #require(ready.action)
        let action = try APIRequest(endpoint: Endpoint<Data>.data(.post, path: ["actions"], body: Data(body.utf8)),
                                    operationID: "op-limit")
        let first = try await session.perform(action)
        let again = try await session.perform(action)
        guard case .completed(200, _) = first else { Issue.record("action not answered: \(first)"); return }
        #expect(first == again, "the same sealed bytes get the Mac's stored answer")
        try server.send("limit")
        #expect(try await server.next().limit?.contains("max_working_nodes = 4") == true)
        await carrier.shutdown()
    }

    // spec: phone-connection/launch/at-home-the-phone-connects-without-the-relay
    @Test func aKnownAddressReachesTheMacWhileTheRelayAndTheLookupNeverAnswer() async throws {
        let server = try IrohFixtureServer()
        defer { server.stop() }
        let ready = try await server.next()
        let deadRelay = try #require(URL(string: "https://127.0.0.1:9"))
        let (session, carrier, connection) = try await Self.session(deviceID: "phone-1", seed: 33, ready: ready, knownBehind: deadRelay)
        await carrier.start()
        await connection.established()

        let read = try APIRequest(endpoint: Endpoint<Data>.data(.get, path: ["capabilities"]), operationID: "read")
        guard case .completed(200, _) = try await session.perform(read) else { Issue.record("no answer"); return }
        #expect(await carrier.route == .direct)
        await carrier.shutdown()
    }

    @Test func aDeviceThisMacNeverPairedIsRefusedAtTheHello() async throws {
        let server = try IrohFixtureServer()
        defer { server.stop() }
        let ready = try await server.next()
        let (session, carrier, _) = try await Self.session(deviceID: "phone-9", seed: 70, ready: ready)
        await carrier.start()
        let read = try APIRequest(endpoint: Endpoint<Data>.data(.get, path: ["capabilities"]), operationID: "read")
        await #expect(throws: IrohCarrierError.unavailable) { try await session.perform(read) }
        #expect(await !carrier.isConnected)
        await carrier.shutdown()
    }

    /// Resolves once the carrier has connected. A read waits for a connection only up to `connectWait`
    /// and is told `.unavailable` when the first attempt fails, so a Mac that is slow to answer the
    /// first dial would fail the first read: the tests read once the connection is there.
    struct Connection: Sendable {
        let events: AsyncStream<IrohCarrier.Event>

        func established() async {
            for await event in events {
                if case .connected = event { return }
            }
        }
    }

    private static func session(deviceID: String, seed: UInt8, ready: IrohFixtureServer.Event,
                                knownBehind relay: URL? = nil) async throws -> (DirectSession, IrohCarrier, Connection) {
        let signing = try P256.Signing.PrivateKey(rawRepresentation: Data(repeating: seed, count: 32))
        let agreement = try P256.KeyAgreement.PrivateKey(rawRepresentation: Data(repeating: seed + 1, count: 32))
        let endpoint = try #require(ready.endpoint)
        let socket = try #require(ready.address)
        let address = try #require(IrohMacAddress(endpointID: endpoint, relay: relay, directAddresses: [socket]))
        let isKnown = relay != nil
        let carrier = IrohCarrier(
            dialer: IrohEndpointDialer(identity: IrohIdentity(pairingSigning: signing, macID: "mac-1")),
            macID: "mac-1", deviceID: deviceID, signing: signing,
            known: { isKnown ? address : nil }, address: {
                guard isKnown else { return address }
                try? await Task.sleep(for: .seconds(600))
                return nil
            }, connectWait: .seconds(10),
            retryDelays: [.milliseconds(100)])
        let (events, observer) = AsyncStream.makeStream(of: IrohCarrier.Event.self)
        await carrier.observe { observer.yield($0) }
        let session = DirectSession(macID: "mac-1", deviceID: deviceID, signing: signing, agreement: agreement,
            macSigning: macSigning.publicKey, macAgreement: macAgreement.publicKey, iroh: carrier)
        return (session, carrier, Connection(events: events))
    }
}
