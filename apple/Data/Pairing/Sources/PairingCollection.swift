import AlondraTransport
import Foundation

/// A local binding identity, not authorization. OIDC issuer is not stored in the legacy
/// pairing contract; callers must still validate the configured provider and owner.
public struct ApprovedPairingID: Codable, Hashable, Sendable {
    public internal(set) var relayURL: URL?
    public let ownerSub: String?
    public let macID: String
    public let deviceID: String

    public init(_ pairing: ApprovedServicePairing) {
        relayURL = pairing.relayURL
        ownerSub = pairing.ownerSub
        macID = pairing.macID
        deviceID = pairing.deviceID
    }
}

/// Versioned storage for approved bindings. Selection remains single-active until
/// notification keys and push bindings support routing by individual binding.
public struct ApprovedPairingCollection: Codable, Sendable {
    public private(set) var pairings: [ApprovedServicePairing]
    public private(set) var selectedID: ApprovedPairingID?

    public init() {
        pairings = []
        selectedID = nil
    }

    public var selected: ApprovedServicePairing? {
        pairings.first { ApprovedPairingID($0) == selectedID }
    }

    /// Account/relay lookup on the canonical relay URL. This does not claim isolation between OIDC issuers.
    public func pairings(ownerSub: String, relayURL: URL) -> [ApprovedServicePairing] {
        let relayURL = RelayURL.canonical(relayURL)
        return pairings.filter { $0.ownerSub == ownerSub && RelayURL.canonical($0.relayURL) == relayURL }
    }

    /// New approvals retain every other binding. Pinned Mac keys may only change
    /// after explicit removal; repeated saves never change a journal's revision.
    public mutating func upsert(_ pairing: ApprovedServicePairing) throws {
        let id = ApprovedPairingID(pairing)
        // A Mac paired without an account is pinned against every saved pairing of that Mac.
        for existing in pairings where existing.macID == pairing.macID && (!pairing.hasRelay || !existing.hasRelay
            || RelayURL.canonical(existing.relayURL) == RelayURL.canonical(pairing.relayURL)
            && existing.ownerSub == pairing.ownerSub) {
            guard existing.macSigningKey == pairing.macSigningKey,
                  existing.macAgreementKey == pairing.macAgreementKey else {
                throw PairingStoreError.identityConflict
            }
        }
        if let existing = pairings.first(where: { ApprovedPairingID($0) == id }) {
            guard existing.signingPrivateKey == pairing.signingPrivateKey,
                  existing.agreementPrivateKey == pairing.agreementPrivateKey else {
                throw PairingStoreError.identityConflict
            }
            // Keep the original approvedAtMs: it contributes to durable journal scope.
        } else {
            pairings.append(pairing)
        }
        selectedID = id
    }

    /// Keeps the addresses a Mac answers on directly. Keys and identity never change here.
    public mutating func updateRoutes(_ id: ApprovedPairingID, routes: [DirectEndpoint], name: String?) -> Bool {
        guard let index = pairings.firstIndex(where: { ApprovedPairingID($0) == id }) else { return false }
        let known = pairings[index].routes ?? []
        let merged = Array((known + routes.filter { !known.contains($0) }).suffix(12))
        let renamed = name.map { !$0.isEmpty && $0 != pairings[index].name } ?? false
        guard merged != known || renamed else { return false }
        pairings[index].routes = merged
        if renamed { pairings[index].name = name }
        return true
    }

    /// Keeps the Mac's iroh endpoint ID. Keys and identity never change here.
    public mutating func updateIrohEndpoint(_ id: ApprovedPairingID, endpoint: String) -> Bool {
        guard IrohIdentity.validEndpointID(endpoint),
              let index = pairings.firstIndex(where: { ApprovedPairingID($0) == id }),
              pairings[index].irohEndpoint != endpoint else { return false }
        pairings[index].irohEndpoint = endpoint
        pairings[index].irohRoute = nil
        return true
    }

    public mutating func updateIrohRoute(_ id: ApprovedPairingID, route: IrohRoute) -> Bool {
        guard let index = pairings.firstIndex(where: { ApprovedPairingID($0) == id }),
              pairings[index].irohRoute != route else { return false }
        pairings[index].irohRoute = route
        return true
    }

    public mutating func remove(_ id: ApprovedPairingID) {
        pairings.removeAll { ApprovedPairingID($0) == id }
        if selectedID == id { selectedID = pairings.first.map(ApprovedPairingID.init) }
    }

    /// A Mac paired on the local network is removed only when the person pairs it again and the new
    /// pairing is saved in the same write, so pinned keys never change without that explicit step.
    public mutating func replaceLocalPairing(of macID: String, with pairing: ApprovedServicePairing) throws {
        pairings.removeAll { $0.macID == macID && !$0.hasRelay }
        try upsert(pairing)
    }

    /// Signing out of the account removes only the pairings that depend on it.
    /// `owner` is the account that stays, when another one took the place of the rest.
    public mutating func removeRelayPairings(exceptOf owner: String? = nil) {
        pairings.removeAll { $0.hasRelay && (owner == nil || $0.ownerSub != owner) }
        if let selectedID, !pairings.contains(where: { ApprovedPairingID($0) == selectedID }) {
            self.selectedID = pairings.first.map(ApprovedPairingID.init)
        }
    }

    public mutating func select(_ id: ApprovedPairingID) throws {
        guard pairings.contains(where: { ApprovedPairingID($0) == id }) else {
            throw PairingStoreError.invalidCollection
        }
        selectedID = id
    }

    private enum CodingKeys: String, CodingKey { case version, pairings, selectedID }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        if !values.contains(.version) {
            // Decode old bytes in memory only. A failed read must never rewrite keys.
            var legacy = try ApprovedServicePairing(from: decoder)
            legacy.relayURL = RelayURL.canonical(ServiceHosts.current(legacy.relayURL))
            pairings = [legacy]
            selectedID = ApprovedPairingID(legacy)
            return
        }
        guard try values.decode(Int.self, forKey: .version) == 1 else {
            throw PairingStoreError.unsupportedVersion
        }
        pairings = try values.decode([ApprovedServicePairing].self, forKey: .pairings).map {
            var pairing = $0
            pairing.relayURL = RelayURL.canonical(ServiceHosts.current(pairing.relayURL))
            return pairing
        }
        selectedID = try values.decodeIfPresent(ApprovedPairingID.self, forKey: .selectedID).map {
            var id = $0
            id.relayURL = RelayURL.canonical(ServiceHosts.current(id.relayURL))
            return id
        }
        let ids = pairings.map(ApprovedPairingID.init)
        guard Set(ids).count == ids.count,
              pairings.isEmpty ? selectedID == nil : selectedID.map(ids.contains) == true else {
            throw PairingStoreError.invalidCollection
        }
        // Refuse contradictory pins even if the serialized IDs differ by device.
        var validated = ApprovedPairingCollection()
        for pairing in pairings { try validated.upsert(pairing) }
    }

    public func encode(to encoder: any Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encode(1, forKey: .version)
        try values.encode(pairings, forKey: .pairings)
        try values.encodeIfPresent(selectedID, forKey: .selectedID)
    }
}
