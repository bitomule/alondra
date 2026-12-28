// implements: app-resend
import AlondraContract
import AlondraFeed
import AlondraTransport
import Foundation

/// How a reply from the daemon reads and looks, the same on iPhone and Mac: the server words it,
/// this only decides whether it is a notice, a question or an error. `result` is the server's
/// typed outcome; a daemon that predates it is read through `message` and `stamp`.
public enum OutcomeStyle: Equatable, Sendable {
    case success(String)
    case failure(String)
    case ask(ActionFeature.ChangedNotice)

    public static var transportFailure: String { SendFailure.unreached.message }

    public static var cardGone: String { String(localized: "Your answer wasn’t sent: this card is no longer on your Mac.") }

    public static var cardGoneWithText: String {
        String(localized: "Your answer wasn’t sent: this card is no longer on your Mac. You can copy your text.")
    }

    public static var cardReplaced: String {
        String(localized: "This card was replaced by a newer one. Your text is in it: read it and send it again.")
    }

    /// Whether what the person wrote has to be kept apart: its card is gone, so it cannot stay on it.
    static func keepsText(_ request: ActionRequest, _ reply: ActionResponse) -> Bool {
        reply.outcome == .noLongerAvailable && request.writtenCard != nil && request.writtenText != nil
    }

    /// The reply to an answer that takes its card out of the queue: one the Mac no longer has says so.
    public init(_ reply: ActionResponse, answering request: ActionRequest) {
        guard !Self.keepsText(request, reply) else {
            self = .failure(reply.replacedBy == nil ? Self.cardGoneWithText : Self.cardReplaced)
            return
        }
        self = reply.outcome == .noLongerAvailable && request.resolvesItsCard ? .failure(Self.cardGone) : Self(reply)
    }

    public var message: String {
        switch self {
        case .success(let message), .failure(let message): message
        case .ask(let changed): changed.title
        }
    }

    public init(_ reply: ActionResponse) {
        if let result = reply.result {
            switch result.kind {
            case .done, .started:
                self = .success(result.title)
            case .refused, .failed:
                self = .failure([result.title, result.body].compactMap { $0 }.joined(separator: " "))
            case .changed:
                guard let next = result.next, let id = next.id else {
                    self = .failure(result.title)
                    return
                }
                self = .ask(.init(title: result.title, body: result.body, actionId: id, button: next.label, resolvesCard: next.resolvesCard))
            case .other:
                self = reply.outcome == .applied
                    ? .success(result.title)
                    : .failure([result.title, result.body].compactMap { $0 }.joined(separator: " "))
            }
            return
        }
        switch reply.outcome {
        case .applied:
            self = .success(reply.message ?? String(localized: "Action completed"))
        case .changed:
            guard let confirm = reply.confirm else {
                self = .failure(reply.message ?? String(localized: "Action failed"))
                return
            }
            self = .ask(.init(title: reply.message ?? String(localized: "This changed"), body: nil,
                              actionId: confirm.actionId, button: confirm.button))
        case .noLongerAvailable, .rejected:
            self = .failure(reply.message ?? String(localized: "Action failed"))
        }
    }
}

/// Why an action got no answer from the daemon. Whether it could have reached the Mac decides the
/// words, and whether pressing again must reuse the same command so the Mac does it only once.
public enum SendFailure: Equatable, Sendable {
    /// Nothing left this device, or the Mac proved it never got it.
    case unreached
    /// The Mac answered with a final explanation.
    case answered(String)
    /// It went out and no answer came back: it may have been done.
    case unsure
    /// The Mac refused it as expired and ran nothing, with the reason in words.
    case unsent(String)

    /// Whether what the person wrote stays here, as a draft to send again, instead of being lost:
    /// the Mac never gave a final answer to it.
    public var keepsDraft: Bool {
        switch self {
        case .unreached, .unsure, .unsent: true
        case .answered: false
        }
    }

    public var message: String {
        switch self {
        case .unsent(let message): message
        case .unreached: String(localized: "Couldn’t reach your Mac. Nothing was sent; try again.")
        case .answered(let message): message
        case .unsure: String(localized: "Your Mac didn’t confirm it. It may have arrived: try again and it won’t be done twice.")
        }
    }

    /// Why the Mac took the request for expired: its clock and this device's disagree when they differ by seconds.
    static func expiredMessage(skewMilliseconds: Int64?) -> String {
        guard let skewMilliseconds else {
            return String(localized: "Your Mac received it after it expired, so nothing was done. Try again.")
        }
        let seconds = Int(abs(skewMilliseconds) / 1000)
        return String(localized: "The clock of your Mac and this device differ by \(seconds) s, so your Mac refused it as expired. Turn on Set Automatically in Date & Time settings on both. Nothing was done.")
    }

    public init(preparation error: any Error) {
        if let error = error as? ViewActionIntentError {
            self = .answered(error == .capacityExceeded
                ? String(localized: "Too many answers are still waiting for your Mac. Nothing was sent; your text is still here.")
                : String(localized: "Alondra couldn’t save your answer on this device. Nothing was sent; your text is still here."))
            return
        }
        let failure = Self(error)
        self = failure == .unsure || error is FeedError
            ? .answered(String(localized: "Alondra couldn’t prepare this request."))
            : failure
    }

    public init(_ error: any Error) {
        switch error {
        case let error as APIError:
            switch error {
            case .inProgress:
                self = .answered(String(localized: "Your Mac is still doing this · Retrying…"))
            case .outcomeUnknown(reason: .interrupted):
                self = .answered(String(localized: "Alondra restarted while doing this and can’t confirm whether it finished. Check whether the change is there; if it isn’t, try again."))
            case .outcomeUnknown(reason: nil):
                self = .unsure
            case .outcomeUnknown:
                self = .answered(String(localized: "Your Mac couldn’t confirm whether this was done. Check whether the change is there; if it isn’t, try again."))
            case .forbidden(_, let detail?, _) where !detail.isEmpty:
                self = .answered(detail)
            case .unauthorized, .forbidden:
                self = .answered(String(localized: "This device is no longer approved. Approve it again from the Mac."))
            case .conflict:
                self = .answered(String(localized: "This changed while you were looking. It’s updated now; try again."))
            case .server(404, _, _, _), .unexpected(404):
                self = .answered(String(localized: "This no longer exists on your Mac. Nothing changed."))
            case .server(let status, _, let detail?, _) where (400..<500).contains(status) && !detail.isEmpty:
                self = .answered(detail)
            case .server, .unexpected:
                self = .answered(String(localized: "Your Mac couldn’t do it. Nothing changed; try again."))
            case .unavailable:
                self = .unsure
            }
        case let error as ActionDeliveryError:
            switch error {
            case .dataReset:
                self = .answered(String(localized: "Your Mac’s data was reset, so this answer no longer applies."))
            case .answeredBefore:
                self = .answered(String(localized: "Your Mac already had this answer."))
            }
        case is ViewActionIntentError, is FeedError:
            self = .answered(String(localized: "Alondra couldn’t save this answer on this device."))
        case DirectSessionError.arrivedExpired(let skew):
            self = .unsent(Self.expiredMessage(skewMilliseconds: skew))
        case DirectSessionError.deviceRevoked:
            self = .answered(String(localized: "This device is no longer approved. Approve it again from the Mac."))
        case is DirectRouteError:
            self = .unreached
        case let error where LoopbackSession.neverSent(error):
            self = .unreached
        default:
            self = .unsure
        }
    }
}

public extension WireAction {
    /// The colour a button is painted in: the server settles it for every client.
    var paintedRole: ActionRole { role ?? .neutral }
}
