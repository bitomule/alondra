// implements: phone-connection/launch
import Foundation
import Network

/// What reached a Mac's iroh endpoint before, kept with the pairing so the app dials at once
/// instead of asking the account and the relay where the Mac is.
public struct IrohRoute: Codable, Equatable, Sendable {
    static let maxAddresses = 12

    /// The iroh relay that admitted this device; nil until one did.
    public var relay: URL?
    /// Where the Mac said its endpoint answers directly, the newest first.
    public private(set) var addresses: [String]

    public init(relay: URL? = nil, addresses: [String] = []) {
        self.relay = relay
        self.addresses = []
        learn(addresses)
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.init(relay: try container.decodeIfPresent(URL.self, forKey: .relay),
                  addresses: try container.decodeIfPresent([String].self, forKey: .addresses) ?? [])
    }

    public mutating func learn(_ found: [String]) {
        var seen: Set<String> = []
        addresses = Array((found.filter(Self.isSocketAddress) + addresses).filter { seen.insert($0).inserted }.prefix(Self.maxAddresses))
    }

    /// `192.0.2.7:4433` or `[2001:db8::7]:4433`, the only forms iroh reads; one it cannot read fails the whole dial.
    static func isSocketAddress(_ text: String) -> Bool {
        guard let colon = text.lastIndex(of: ":"), let port = UInt16(text[text.index(after: colon)...]), port > 0 else { return false }
        let host = text[..<colon]
        if host.hasPrefix("["), host.hasSuffix("]") {
            let address = String(host.dropFirst().dropLast())
            return !address.contains("%") && IPv6Address(address) != nil
        }
        return host.split(separator: ".").count == 4 && IPv4Address(String(host)) != nil
    }
}
