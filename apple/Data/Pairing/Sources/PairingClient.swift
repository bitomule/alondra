import CryptoKit
import Foundation
import AlondraTransport

/// Implements the iPhone half of the Mac-owned, encrypted service pairing handshake.
/// The caller supplies identity only after OIDC has verified the bearer and subject.
public actor PairingClient {
    private struct Attempt {
        let invitation: PairingInvitation
        let authorization: PairingAuthorization
        let deviceID: String
        let signingPrivateKey: Data
        let agreementPrivateKey: Data
        let signingPublicKey: String
        let agreementPublicKey: String
        let replacesExisting: Bool
    }

    private let transport: any HTTPTransport
    private let store: any ApprovedPairingStore
    private let now: @Sendable () -> Date
    private let sleep: @Sendable (Duration) async throws -> Void
    private var attempts: [UUID: Attempt] = [:]

    /// How long the approval poll waits between asks, and after a failure that may pass.
    static let pollInterval = Duration.seconds(2)

    public init(
        transport: (any HTTPTransport)? = nil,
        store: any ApprovedPairingStore = KeychainApprovedPairingStore(),
        now: @escaping @Sendable () -> Date = { Date() },
        sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
    ) {
        self.transport = transport ?? AlondraAPIClient.makeHTTPTransport()
        self.store = store
        self.now = now
        self.sleep = sleep
    }

    public func approvedPairings() throws -> ApprovedPairingCollection { try store.loadCollection() }
    public func selectApprovedPairing(_ id: ApprovedPairingID) throws { try store.select(id) }
    /// Synchronous compensation lets a MainActor owner check its generation and
    /// restore the preference without an actor hop after logout validation.
    public nonisolated func restoreApprovedSelection(_ previous: ApprovedPairingID, ifSelected attempted: ApprovedPairingID) throws {
        try store.restoreSelection(previous, ifSelected: attempted)
    }
    public func discardAllAttempts() { attempts.removeAll() }

    public func approvedPairing() throws -> ApprovedServicePairing? { try store.load() }

    public func removeApprovedPairing() throws {
        attempts.removeAll()
        try store.delete()
    }

    /// Signing out removes the account's pairings and keeps the ones made on the local network.
    public func removeRelayPairings(exceptOf owner: String? = nil) throws {
        attempts.removeAll()
        try store.modify { $0.removeRelayPairings(exceptOf: owner) }
    }

    public func removePairing(_ id: ApprovedPairingID) throws {
        try store.modify { $0.remove(id) }
    }

    public func removePairings(_ ids: Set<ApprovedPairingID>) throws {
        try store.modify { collection in
            for id in ids { collection.remove(id) }
        }
    }

    /// Writes only when something new was learned, so Bonjour updates do not churn the Keychain.
    public func updateRoutes(_ id: ApprovedPairingID, routes: [DirectEndpoint], name: String?) throws {
        var probe = try store.loadCollection()
        guard probe.updateRoutes(id, routes: routes, name: name) else { return }
        try store.modify { _ = $0.updateRoutes(id, routes: routes, name: name) }
    }

    public func updateIrohEndpoint(_ id: ApprovedPairingID, endpoint: String) throws {
        var probe = try store.loadCollection()
        guard probe.updateIrohEndpoint(id, endpoint: endpoint) else { return }
        try store.modify { _ = $0.updateIrohEndpoint(id, endpoint: endpoint) }
    }

    public func updateIrohRoute(_ id: ApprovedPairingID, route: IrohRoute) throws {
        var probe = try store.loadCollection()
        guard probe.updateIrohRoute(id, route: route) else { return }
        try store.modify { _ = $0.updateIrohRoute(id, route: route) }
    }

    /// Submit a candidate. The returned code must remain visible until the Mac owner types it.
    /// `replacing` is a Mac already paired here that the person chose to pair again: its old
    /// pairing stays until the new one is approved and saved.
    public func begin(
        qrPayload: String, authorization: PairingAuthorization, displayName: String,
        rejectExistingMac: Bool = false, replacing replacedMacID: String? = nil
    ) async throws -> PairingPending {
        let invitation = try PairingInvitation(qrPayload: qrPayload)
        let start = currentMs()
        try Task.checkCancellation()
        guard invitation.expiresAtMs > start + 5_000,
              !displayName.isEmpty, displayName.utf8.count <= 80,
              !displayName.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains) else {
            throw PairingError.invalidInvitation
        }
        let replacesExisting = invitation.macID == replacedMacID
        if rejectExistingMac, !replacesExisting, try store.loadCollection().pairings.contains(where: {
            $0.ownerSub == authorization.ownerSub && $0.macID == invitation.macID &&
                RelayURL.canonical($0.relayURL) == RelayURL.canonical(invitation.url)
        }) { throw PairingError.alreadyLinked }
        let signing = P256.Signing.PrivateKey()
        let agreement = P256.KeyAgreement.PrivateKey()
        let signingBytes = signing.publicKey.x963Representation
        let signingPublic = PairingWire.encode(signingBytes)
        let agreementPublic = PairingWire.encode(agreement.publicKey.x963Representation)
        let deviceID = "phone-" + PairingWire.encode(try PairingWire.random(16))
        let comparisonNonce = PairingWire.encode(try PairingWire.random(16))
        let comparisonCode = PairingWire.comparisonCode(macID: invitation.macID, sessionID: invitation.sessionID,
            signingKey: signingPublic, agreementKey: agreementPublic, nonce: comparisonNonce)
        let expiry = min(start + 600_000, invitation.expiresAtMs)
        guard let macAgreement = PairingWire.decode(invitation.macAgreementKey) else {
            throw PairingError.invalidInvitation
        }
        let recipient = try P256.KeyAgreement.PublicKey(x963Representation: macAgreement)
        let plain = PairingCandidatePlain(deviceID: deviceID, signingKey: signingPublic,
            agreementKey: agreementPublic, displayName: displayName,
            ownerSub: authorization.ownerSub, sessionID: invitation.sessionID, comparisonNonce: comparisonNonce)
        let envelope = try Envelope.seal(
            route: invitation.macID, sender: deviceID, recipient: invitation.macID,
            requestID: invitation.sessionID, kind: "pairing",
            expiresAtMilliseconds: expiry, plaintext: JSONEncoder().encode(plain),
            senderKey: signing, recipientKey: recipient)
        let candidate = PairingCandidate(secret: invitation.secret, deviceID: deviceID,
            signingKey: signingPublic, envelope: envelope)
        let body = try JSONEncoder().encode(candidate)
        let connection = try connection(at: invitation.url, deviceID: deviceID, signing: signing, authorization: authorization)
        let route = "/v1/pairings/\(invitation.sessionID)/candidates"
        let response = try await connection.pairingRequest(method: "POST", target: route, body: body)
        try Task.checkCancellation()
        guard response.status == 202 else { throw PairingError.unexpectedStatus(response.status) }
        let id = UUID()
        attempts[id] = Attempt(invitation: invitation, authorization: authorization,
            deviceID: deviceID, signingPrivateKey: signing.rawRepresentation,
            agreementPrivateKey: agreement.rawRepresentation,
            signingPublicKey: signingPublic, agreementPublicKey: agreementPublic, replacesExisting: replacesExisting)
        return PairingPending(attemptID: id, comparisonCode: comparisonCode,
            expiresAtMs: invitation.expiresAtMs)
    }

    /// Polls until the Mac approves or the QR expires. A cut, a relay that fails for a moment or an
    /// access token the relay refused waits and asks again, with the token renewed, until the QR
    /// expires: the Mac may still approve this phone, and its keys must still exist then.
    /// Cancellation stops the poll without saving keys.
    public func waitForApproval(_ id: UUID) async throws -> ApprovedServicePairing {
        guard let attempt = attempts[id] else { throw PairingError.missingAttempt }
        let signing = try P256.Signing.PrivateKey(rawRepresentation: attempt.signingPrivateKey)
        let route = "/v1/pairings/\(attempt.invitation.sessionID)/approval"
        let connection = try connection(at: attempt.invitation.url, deviceID: attempt.deviceID,
            signing: signing, authorization: attempt.authorization)
        while true {
            try Task.checkCancellation()
            guard currentMs() < attempt.invitation.expiresAtMs else {
                attempts.removeValue(forKey: id)
                throw PairingError.expired
            }
            let response: HTTPReply
            do {
                _ = try await connection.bootstrap()
                response = try await connection.pairingRequest(method: "GET", target: route, body: Data())
            } catch where Self.passes(error) {
                try await sleep(Self.pollInterval)
                continue
            }
            let body = response.body
            switch response.status {
            case 204, 401, 408, 429, 500...599:
                try await sleep(Self.pollInterval)
            case 200:
                let proof = try JSONDecoder().decode(PairingApprovalProof.self, from: body)
                try proof.verify(invitation: attempt.invitation,
                    authorization: attempt.authorization, deviceID: attempt.deviceID,
                    signingKey: attempt.signingPublicKey,
                    agreementKey: attempt.agreementPublicKey, nowMs: currentMs())
                try Task.checkCancellation()
                guard attempts[id] != nil else { throw PairingError.missingAttempt }
                var approved = ApprovedServicePairing(relayURL: attempt.invitation.url,
                    macID: attempt.invitation.macID, deviceID: attempt.deviceID,
                    ownerSub: attempt.authorization.ownerSub,
                    macSigningKey: attempt.invitation.macSigningKey,
                    macAgreementKey: attempt.invitation.macAgreementKey,
                    signingPrivateKey: attempt.signingPrivateKey,
                    agreementPrivateKey: attempt.agreementPrivateKey,
                    approvedAtMs: currentMs())
                approved.irohEndpoint = attempt.invitation.macIrohEndpoint
                // Linking the account to a Mac already paired on the local network replaces that
                // pairing: the relay one keeps its direct routes and the Mac appears once.
                try store.modify { collection in
                    if attempt.replacesExisting {
                        for old in collection.pairings where old.macID == approved.macID && old.hasRelay
                            && old.ownerSub == approved.ownerSub && RelayURL.canonical(old.relayURL) == approved.relayURL {
                            collection.remove(ApprovedPairingID(old))
                        }
                    }
                    try collection.upsert(approved)
                    for local in collection.pairings where local.macID == approved.macID && !local.hasRelay {
                        _ = collection.updateRoutes(ApprovedPairingID(approved), routes: local.routes ?? [], name: local.name)
                        collection.remove(ApprovedPairingID(local))
                    }
                    try collection.select(ApprovedPairingID(approved))
                }
                attempts.removeValue(forKey: id)
                return approved
            case 404:
                attempts.removeValue(forKey: id)
                throw PairingError.expired
            default:
                throw PairingError.unexpectedStatus(response.status)
            }
        }
    }

    public func discard(_ id: UUID) { attempts.removeValue(forKey: id) }

    /// A failure the next ask may not meet: the network or a relay that cannot answer right now.
    private static func passes(_ error: any Error) -> Bool {
        switch error {
        case let error as URLError: error.code != .cancelled
        case RelayWireError.admissionFull: true
        case RelayWireError.server(let status): status >= 500
        default: false
        }
    }

    private func currentMs() -> UInt64 { UInt64(max(0, now().timeIntervalSince1970 * 1_000)) }

    private func connection(at base: URL, deviceID: String, signing: P256.Signing.PrivateKey,
                            authorization: PairingAuthorization) throws -> any Transport {
        let now = self.now
        return try AlondraAPIClient.makeTransport(base: base, deviceID: deviceID, signing: signing,
            bearer: authorization.bearer, bearerRefusedForToken: authorization.refused, transport: transport,
            now: { UInt64(max(0, now().timeIntervalSince1970 * 1_000)) })
    }
}
