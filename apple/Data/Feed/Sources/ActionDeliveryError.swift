import AlondraTransport
import Foundation

/// Why an answer can never reach the Mac, however many times it is sent.
public enum ActionDeliveryError: Error, Equatable, Sendable {
    /// The Mac's data was reset after the answer was given: what it answered no longer exists.
    case dataReset
    /// The Mac already settled this answer and no longer holds what it replied.
    case answeredBefore
}

/// The Mac could not be reached now; the answer is kept on this device and goes on its own once
/// the Mac answers.
public struct AnswerKeptForLater: Error, Equatable, Sendable {
    public init() {}
}

/// The Mac could not be reached and the answer could not be kept either: it was not sent.
public struct AnswerNotSent: Error, Equatable, Sendable {
    public init() {}
}

/// Whether sending an answer again can still change how it ends.
enum ActionDeliveryDisposition: Equatable {
    case retry
    case final

    init(_ error: any Error) {
        switch error {
        case let error as APIError:
            switch error {
            case .inProgress: self = .retry
            case let .outcomeUnknown(reason): self = reason == nil ? .retry : .final
            case .unauthorized, .forbidden: self = .final
            case let .conflict(kind, detail, _):
                self = (kind.map { $0 == Self.outcomeUnknown } ?? (detail == Self.outcomeUnknown)) ? .retry : .final
            case let .server(status, _, _, _): self = Self.retries(status) ? .retry : .final
            case let .unexpected(status): self = Self.retries(status) ? .retry : .final
            case .unavailable: self = .retry
            }
        case let error as OperationError:
            self = error == .outcomeUnknown || error == .sealExpired ? .retry : .final
        case let error as ViewActionIntentError:
            self = error == .capacityExceeded ? .retry : .final
        case is ActionDeliveryError, is FeedError, is DirectSessionError:
            self = .final
        case let error as SealedRequestError:
            self = error == .operationIdentityConflict || error == .invalidRequest ? .final : .retry
        default:
            self = .retry
        }
    }

    /// The `kind` of a 409 whose outcome the Mac could not tell. Daemons from before `kind` send
    /// the same code alone in `error`.
    private static let outcomeUnknown = "outcome_unknown"

    private static func retries(_ status: Int) -> Bool {
        status >= 500 || status == 408 || status == 429
    }
}
