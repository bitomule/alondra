import AlondraContract
import AlondraTransport
import Foundation

/// What `MonitoredOperations` saw of one request; the connection adds the Mac and the network.
public struct RequestObservation: Equatable, Sendable {
    public var operation: String
    public var method: String
    public var kind: String
    public var route: ConnectionRoute?
    public var duration: Duration
    public var outcome: ConnectionMeasurement.Outcome
    public var status: Int?
    public var error: String?
    /// The screen whose view or action this request carried, such as `home` or `card`.
    public var screen: String?
    /// The error code the Mac gave when it refused the request, such as `payload_too_large`.
    public var reason: String?

    public init(operation: String, method: String, kind: String, route: ConnectionRoute?, duration: Duration,
                outcome: ConnectionMeasurement.Outcome, status: Int? = nil, error: String? = nil,
                screen: String? = nil, reason: String? = nil) {
        self.operation = operation; self.method = method; self.kind = kind; self.route = route
        self.duration = duration; self.outcome = outcome; self.status = status; self.error = error
        self.screen = screen; self.reason = reason
    }

    /// The screen a request is for: the view's name without its id or query, or `action`.
    static func screen(of path: String) -> String? {
        let segments = path.drop(while: { $0 == "/" }).split(separator: "/", maxSplits: 1)
        switch segments.first {
        case "actions": return "action"
        case "views":
            guard segments.count == 2 else { return nil }
            let name = segments[1].prefix(while: { $0 != ":" && $0 != "?" })
            return isPlainWord(name) ? String(name) : nil
        default: return nil
        }
    }

    /// The code in a refusal's body, when it is a plain word and not text a person or server wrote.
    static func reason(inBody body: Data) -> String? {
        guard let object = try? JSONSerialization.jsonObject(with: body) as? [String: Any] else { return nil }
        let nested = (object["body"] as? [String: Any])?["error"] as? String
        guard let code = nested ?? object["error"] as? String, isPlainWord(Substring(code)) else { return nil }
        return code
    }

    private static func isPlainWord(_ word: Substring) -> Bool {
        !word.isEmpty && word.count <= 40 && word.allSatisfy { $0.isASCII && ($0.isLowercase || $0 == "-" || $0 == "_") }
    }

    /// Only the route name: ids, queries and anything that is not a plain lowercase word are dropped.
    static func kind(of path: String) -> String {
        let first = path.drop(while: { $0 == "/" }).prefix(while: { $0 != "/" && $0 != "?" })
        guard !first.isEmpty, first.count <= 40, first.allSatisfy({ $0.isASCII && ($0.isLowercase || $0 == "-") }) else {
            return "other"
        }
        return String(first)
    }

    /// The error's type and case, never text a server or the system put in it.
    static func label(_ error: any Error) -> String {
        switch error {
        case let error as URLError: "URLError(\(error.code.rawValue))"
        case let error as RelayWireError: "RelayWireError.\(error)"
        case let error as OperationError: "OperationError.\(error)"
        case let error as DirectRouteError: "DirectRouteError.\(error)"
        case let error as DirectSessionError: "DirectSessionError.\(error)"
        case let error as SealedRequestError: "SealedRequestError.\(error)"
        case let error as IrohCarrierError: "IrohCarrierError.\(error)"
        case let error as APIError:
            switch error {
            case .inProgress: "APIError.inProgress"
            case .outcomeUnknown: "APIError.outcomeUnknown"
            case .unauthorized: "APIError.unauthorized"
            case .forbidden: "APIError.forbidden"
            case .conflict: "APIError.conflict"
            case .server(let status, _, _, _): "APIError.server(\(status))"
            case .unavailable: "APIError.unavailable"
            case .unexpected(let status): "APIError.unexpected(\(status))"
            }
        default: String(describing: type(of: error))
        }
    }
}
