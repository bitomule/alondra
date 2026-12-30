import Foundation

/// The Mac's answer to the sealed `GET /routes`: where it can be reached without the relay.
public struct DirectRoutesReply: Decodable, Sendable {
    struct Tailnet: Decodable, Sendable {
        let ip: String
        let name: String?
    }

    let port: UInt16
    let lan: [String]
    let tailscale: Tailnet?
    let iroh: String?
    let irohAddresses: [String]?

    enum CodingKeys: String, CodingKey {
        case port, lan, tailscale
        case iroh = "iroh_endpoint"
        case irohAddresses = "iroh_addrs"
    }

    /// The Mac's iroh endpoint ID, when it has one.
    public var irohEndpoint: String? { iroh.flatMap { IrohIdentity.validEndpointID($0) ? $0 : nil } }

    /// Where that endpoint answers without the relay; none from a Mac that does not say.
    public var irohDirectAddresses: [String] { irohAddresses ?? [] }

    public var endpoints: [DirectEndpoint] {
        var all = lan.map { DirectEndpoint(host: $0, port: port, kind: .localNetwork) }
        if let tailscale {
            all.append(DirectEndpoint(host: tailscale.ip, port: port, kind: .tailscale))
            if let name = tailscale.name?.trimmingCharacters(in: CharacterSet(charactersIn: ".")), !name.isEmpty {
                all.append(DirectEndpoint(host: name, port: port, kind: .tailscale))
            }
        }
        return all.filter(\.isValid)
    }
}
