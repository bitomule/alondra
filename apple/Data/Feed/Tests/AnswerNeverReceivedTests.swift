// implements: app-resend
@testable import AlondraFeed
@testable import AlondraTransport
import AlondraContract
import AlondraTestSupport
import CryptoKit
import Foundation
import Testing

/// What the Mac holds: it loses every action until it is asked for one, says it has no record of
/// it, and from then on does what arrives, once per ID.
private struct Ledger {
    private var asked = false
    private(set) var received: [String] = []
    private(set) var done: [String: ActionRequest] = [:]
    private(set) var effects = 0
    private(set) var reports: [Data] = []

    mutating func answer(method: String, path: String, id: String, body: Data?) throws -> (status: Int, body: Data) {
        switch (method, path) {
        case ("POST", "/actions"):
            received.append(id)
            guard asked else { throw URLError(.networkConnectionLost) }
            if done[id] == nil {
                effects += 1
                done[id] = try ContractCodec.decode(ActionRequest.self, from: #require(body))
            }
            return (200, Data(#"{"protocol":1,"outcome":"applied","stamp":"Answered","revision":2}"#.utf8))
        case ("GET", let path) where path.hasPrefix("/operation-results/"):
            asked = true
            return (404, Data(#"{"kind":"outcome_unknown","reason":"not_found"}"#.utf8))
        case ("GET", let path) where path.hasPrefix("/operation-journal?"):
            return (200, Self.journal(acknowledged: nil))
        case ("POST", "/operation-journal/ack"):
            let sent = try #require(body)
            let ranges = try #require(try JSONSerialization.jsonObject(with: sent) as? [String: Any])["ranges"]
            return (200, Self.journal(acknowledged: ranges))
        default:
            reports.append(body ?? Data())
            return (200, Data("{}".utf8))
        }
    }

    private static func journal(acknowledged ranges: Any?) -> Data {
        var state: [String: Any] = ["protocol": 1, "data_epoch": "epoch", "generation": 1, "max_pending": 128, "max_ranges": 129,
                                    "max_sequence": 9_007_199_254_740_991 as Int64]
        if let ranges { state["acknowledged"] = true; state["ranges"] = ranges }
        return try! JSONSerialization.data(withJSONObject: state)
    }
}

/// The Mac behind the home network or the relay: everything travels sealed.
private actor SealedMac: HTTPTransport {
    let macSigning = P256.Signing.PrivateKey()
    let macAgreement = P256.KeyAgreement.PrivateKey()
    let deviceSigning = P256.Signing.PrivateKey()
    let deviceAgreement = P256.KeyAgreement.PrivateKey()
    private(set) var ledger = Ledger()

    var identity: DirectMacIdentity {
        DirectMacIdentity(macID: "mac-fixture", name: "Fixture", signingKey: Base64URL.encode(macSigning.publicKey.x963Representation),
                          agreementKey: Base64URL.encode(macAgreement.publicKey.x963Representation))
    }

    func send(_ request: URLRequest) async throws -> HTTPReply {
        if request.url?.path == "/direct/hello" { return HTTPReply(status: 200, body: try JSONEncoder().encode(identity)) }
        let envelope = try JSONDecoder().decode(Envelope.self, from: #require(request.httpBody))
        let bytes = try envelope.open(senderKey: deviceSigning.publicKey, recipientKey: macAgreement,
            sender: "phone", recipient: "mac-fixture", route: "mac-fixture", nowMilliseconds: 1_000)
        let payload = try #require(try JSONSerialization.jsonObject(with: bytes) as? [String: Any])
        let body = try payload["body"].map { try JSONSerialization.data(withJSONObject: $0) }
        let answer = try ledger.answer(method: #require(payload["method"] as? String), path: #require(payload["path"] as? String),
                                       id: envelope.requestID, body: body)
        let plain = try JSONSerialization.data(withJSONObject: [
            "status": answer.status, "body": JSONSerialization.jsonObject(with: answer.body)])
        let sealed = try Envelope.seal(route: "mac-fixture", sender: "mac-fixture", recipient: "phone", requestID: envelope.requestID,
            kind: "response", expiresAtMilliseconds: 121_000, plaintext: plain, senderKey: macSigning, recipientKey: deviceAgreement.publicKey)
        return HTTPReply(status: 200, body: try JSONEncoder().encode(sealed))
    }

    func session(directory: URL) throws -> DirectSession {
        let http = DirectHTTP(transport: self)
        let router = DirectRouter(pinned: identity, saved: [DirectEndpoint(host: "127.0.0.1", port: 47810, kind: .localNetwork)], http: http)
        let scope = EnvelopeJournalScope(relay: URL(string: "https://relay.fixture.invalid")!, macID: "mac-fixture",
            deviceID: "phone", credentialRevision: "approved-key")
        return DirectSession(macID: "mac-fixture", deviceID: "phone", signing: deviceSigning, agreement: deviceAgreement,
            macSigning: macSigning.publicKey, macAgreement: macAgreement.publicKey, router: router, http: http,
            journal: try EnvelopeJournal(scope: scope, directory: directory), now: { 1_000 }, pause: { _ in })
    }
}

/// The Mac as its own app reaches it.
private actor LocalMac: HTTPTransport {
    private(set) var ledger = Ledger()

    func send(_ request: URLRequest) async throws -> HTTPReply {
        let url = try #require(request.url)
        let body = request.httpBody
        let command = body.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }?["command_id"] as? String
        let answer = try ledger.answer(method: #require(request.httpMethod), path: url.path + (url.query.map { "?" + $0 } ?? ""),
                                       id: command ?? "", body: body)
        return HTTPReply(status: answer.status, body: answer.body)
    }
}

@Suite(.temporaryFiles) struct AnswerNeverReceivedTests {
    private func deliver(over operations: any OperationAPI, client: ViewClient) async throws -> (ActionRequest, ActionResponse) {
        let api = AlondraAPIClient(serviceURL: URL(string: "https://service.fixture.invalid")!, deviceID: "phone", operations: operations)
        let store = try await ViewActionIntentStore(directory: TestFiles.directory(), keyMaterial: Data(repeating: 9, count: 32),
            scope: ActionIntentScope(service: "paired-mac", device: "phone", credentialRevision: "credential"))
        let sender = ViewActionSender(transport: api, intents: store)
        let prepared = try await sender.prepare(ActionRequest(commandId: "10000000-0000-4000-8000-000000000001", dataEpoch: "epoch",
            client: client, lang: "en", actionId: "ans:question-1@4", input: ActionInput(text: "Try the second build"), resolvesCard: true))
        let events = Task {
            while !Task.isCancelled {
                await sender.retryNow()
                await Task.yield()
            }
        }
        defer { events.cancel() }
        let response = try await sender.deliver(prepared)
        await sender.drainDeliveries()
        await sender.drainRetirement()
        #expect(await sender.unresolvedCommandIDs().isEmpty)
        return (prepared, response)
    }

    private func expectDoneOnce(_ ledger: Ledger, _ request: ActionRequest, _ response: ActionResponse) {
        #expect(response.outcome == .applied)
        #expect(Set(ledger.received) == [request.commandId], "every try carries the same id")
        #expect(ledger.received.count > 1, "it went again")
        #expect(ledger.effects == 1)
        #expect(ledger.done[request.commandId]?.input.text == "Try the second build")
        #expect(ledger.reports.isEmpty, "nothing failed")
    }

    // spec: app-resend/delivery/an-answer-the-mac-never-got-is-sent-again-and-done-once [unit]
    @Test func anAnswerTheMacNeverGotGoesAgainOverTheHomeNetworkOrTheRelay() async throws {
        let mac = SealedMac()
        let session = try await mac.session(directory: TestFiles.directory())
        let (request, response) = try await deliver(over: session, client: .ios)
        expectDoneOnce(await mac.ledger, request, response)
        await session.deactivate()
    }

    // spec: app-resend/delivery/an-answer-the-mac-never-got-is-sent-again-and-done-once [unit]
    @Test func anAnswerTheMacNeverGotGoesAgainFromTheMacsOwnApp() async throws {
        let identity = LoopbackIdentityStore(directory: try TestFiles.directory(), makeKey: { .software(P256.Signing.PrivateKey()) })
        _ = try await identity.signingKey()
        try await identity.save(deviceID: "fixture-mac-client")
        let mac = LocalMac()
        let session = LoopbackSession(identity: identity, deviceName: "Fixture", requestClock: .running, transport: mac)
        let (request, response) = try await deliver(over: session, client: .mac)
        expectDoneOnce(await mac.ledger, request, response)
        await session.deactivate()
    }
}
