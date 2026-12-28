// implements: app-resend
import Foundation

/// Why this device could not deliver an answer, as the Mac writes it to its log: what failed and
/// where, never what the person wrote, on which card or from which device.
public struct DeliveryFailure: Codable, Equatable, Sendable {
    public enum Client: String, Codable, Sendable { case ios, mac }
    public enum Stage: String, Codable, Sendable { case prepare, send }

    public let client: Client
    public let stage: Stage
    public let cause: String
    public let code: Int

    /// The Mac takes the name of an error and nothing else: 1 to 80 letters, digits, dots, hyphens or underscores.
    public init(client: Client, stage: Stage, cause: String, code: Int) {
        let allowed = cause.unicodeScalars.map { scalar -> Character in
            let named = scalar.isASCII && (scalar.properties.isAlphabetic || scalar.properties.numericType != nil || ".-_".unicodeScalars.contains(scalar))
            return named ? Character(scalar) : "_"
        }
        self.client = client; self.stage = stage; self.code = code
        self.cause = allowed.isEmpty ? "unknown" : String(allowed.prefix(80))
    }
}

public extension AlondraAPIClient {
    func reportDeliveryFailure(_ failure: DeliveryFailure) async throws {
        _ = try await send(Endpoint<Data>.data(.post, path: ["delivery-failures"], body: try JSONEncoder().encode(failure)),
                           operationID: "control-" + UUID().uuidString)
    }
}
