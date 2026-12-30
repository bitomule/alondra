import AlondraPairing
import AlondraTransport
import CryptoKit
import Foundation

func wire(_ bytes: Data) -> String {
    bytes.base64EncodedString().replacingOccurrences(of: "+", with: "-")
        .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
}

/// A Mac paired through the account that answers sealed requests as the daemon does: it says what it
/// can do in every answer, and holds the question of what changed until something does.
actor PairedMac {
    static let owner = "owner-a"
    static let homeAddress = "192.168.1.20:4433"

    nonisolated let id: String
    nonisolated let pairing: ApprovedServicePairing
    nonisolated let endpointID: String
    private let signing = P256.Signing.PrivateKey()
    private let agreement = P256.KeyAgreement.PrivateKey()
    private let phone = P256.Signing.PrivateKey()
    private let phoneAgreement = P256.KeyAgreement.PrivateKey()
    private var versions = ["home": "v1", "tasks": "v1", "card:a": "v1", "task:a": "v1"]
    private var acceptsPhone = true
    private(set) var requests: [String] = []
    private var held: [CheckedContinuation<Void, Never>] = []
    private var listening: [(enough: @Sendable ([String]) -> Bool, continuation: CheckedContinuation<Void, Never>)] = []
    private var waitingForHold: [CheckedContinuation<Void, Never>] = []

    init(_ id: String) {
        self.id = id
        let endpoint = IrohIdentity(pairingSigning: signing, macID: id).endpointIDHex
        endpointID = endpoint
        var pairing = ApprovedServicePairing(relayURL: URL(string: "https://api.getalondra.com"), macID: id, deviceID: "phone-of-\(id)",
            ownerSub: Self.owner, macSigningKey: wire(signing.publicKey.x963Representation),
            macAgreementKey: wire(agreement.publicKey.x963Representation), signingPrivateKey: phone.rawRepresentation,
            agreementPrivateKey: phoneAgreement.rawRepresentation, approvedAtMs: 1)
        pairing.name = id
        pairing.irohEndpoint = endpoint
        self.pairing = pairing
    }

    nonisolated func title(of key: String) -> String { "\(key) of \(id)" }

    /// The views asked for, one by one.
    var reads: [String] {
        requests.filter { $0.hasPrefix("/views/") }
            .map { String($0.dropFirst("/views/".count).prefix { $0 != "?" }).removingPercentEncoding! }
    }

    func forgetRequests() { requests = [] }

    func change(_ key: String, to version: String) {
        versions[key] = version
        letGo()
    }

    /// Every request is refused from now on, the one held included.
    func stopAccepting() {
        acceptsPhone = false
        letGo()
    }

    func letGo() {
        held.forEach { $0.resume() }
        held = []
    }

    func heard(_ enough: @escaping @Sendable ([String]) -> Bool) async {
        if enough(requests) { return }
        await withCheckedContinuation { listening.append((enough, $0)) }
    }

    /// Returns while the phone waits for something to change: it has asked for everything it wanted.
    func holding() async {
        if !held.isEmpty { return }
        await withCheckedContinuation { waitingForHold.append($0) }
    }

    func answer(_ body: Data) async throws -> Data {
        let request = try JSONDecoder().decode(Envelope.self, from: body)
        let plain = try request.open(senderKey: phone.publicKey, recipientKey: agreement, sender: pairing.deviceID,
                                     recipient: id, route: id, nowMilliseconds: nil)
        let asked = try JSONSerialization.jsonObject(with: plain) as! [String: Any]
        let path = asked["path"] as! String
        requests.append(path)
        listening.removeAll { waiting in
            guard waiting.enough(requests) else { return false }
            waiting.continuation.resume()
            return true
        }
        let reply = try await reply(to: URLComponents(string: path)!)
        guard acceptsPhone else {
            return try seal(["status": 403, "error": "device_revoked", "body": ["error": "device_revoked"]], for: request, as: "revoked")
        }
        return try seal(["status": reply.status, "body": reply.body], for: request, as: "response")
    }

    private func reply(to asked: URLComponents) async throws -> (status: Int, body: [String: Any]) {
        let query = Dictionary(uniqueKeysWithValues: (asked.queryItems ?? []).map { ($0.name, $0.value ?? "") })
        var answer: [String: Any] = ["protocol": 1, "cursor": "c", "data_epoch": "epoch-of-\(id)", "status": Self.status,
                                     "service": ["version": "test", "views_protocol": ["min": 1, "max": 1], "capabilities": ["model_selection"]]]
        switch asked.path {
        case "/routes":
            return (200, ["port": 4747, "lan": [String](), "iroh_endpoint": endpointID, "iroh_addrs": [Self.homeAddress]])
        case "/changes":
            if query["wait"] != "0", stale(query).isEmpty { await hold() }
            answer["stale"] = stale(query)
            answer["reset"] = false
            answer["superseded"] = false
            return (200, answer)
        case let path where path.hasPrefix("/views/"):
            let key = String(path.dropFirst("/views/".count))
            guard let version = versions[key] else { return (404, ["error": "not_found"]) }
            if query["known"] == version { return (200, ["protocol": 1, "unchanged": true, "cursor": "c"]) }
            answer["view"] = key
            answer["key"] = key
            answer["client"] = "mac"
            answer["version"] = version
            answer["title"] = title(of: key)
            answer["sections"] = [Any]()
            return (200, answer)
        default:
            return (404, ["error": "not_found"])
        }
    }

    private func stale(_ query: [String: String]) -> [String] {
        (query["views"] ?? "").split(separator: ",").compactMap { view in
            guard let at = view.lastIndex(of: "@") else { return nil }
            let key = String(view[..<at])
            return versions[key] == String(view[at...].dropFirst()) ? nil : key
        }
    }

    private func hold() async {
        waitingForHold.forEach { $0.resume() }
        waitingForHold = []
        await withCheckedContinuation { held.append($0) }
    }

    private func seal(_ answer: [String: Any], for request: Envelope, as kind: String) throws -> Data {
        let sealed = try Envelope.seal(route: id, sender: id, recipient: pairing.deviceID, requestID: request.requestID, kind: "response",
            expiresAtMilliseconds: UInt64(Date().timeIntervalSince1970 * 1000) + 60_000,
            plaintext: JSONSerialization.data(withJSONObject: answer), senderKey: signing, recipientKey: phoneAgreement.publicKey)
        return Data("{\"\(kind)\":".utf8) + (try JSONEncoder().encode(sealed)) + Data("}".utf8)
    }

    private static var status: [String: Any] {
        ["version": "s", "summary": "Ready", "badge": 0, "counts": [Any](), "gauges": [Any](),
         "orchestrator": ["text": "idle", "tone": "neutral"]]
    }
}
