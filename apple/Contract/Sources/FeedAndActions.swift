// implements: app-resend
import Foundation

public struct ViewFeed: Codable, Equatable, Sendable {
    public let protocolVersion: UInt32
    public let cursor: String
    public let dataEpoch: String
    public let status: ViewStatus
    public let stale: [String]
    public let reset: Bool
    public let superseded: Bool
    public let service: ViewService?
    enum CodingKeys: String, CodingKey { case protocolVersion = "protocol"; case cursor, dataEpoch = "data_epoch", status, stale, reset, superseded, service }
}

public struct OpenViewVersion: Codable, Equatable, Sendable {
    public let key: String
    public let version: String
    public init(key: String, version: String) { self.key = key; self.version = version }
    public var feedValue: String { "\(key)@\(version)" }
}

public struct ActionInput: Codable, Equatable, Sendable {
    public let text: String?
    public let attachments: [String]?
    public let comments: [ActionComment]?
    public let fields: [String: JSONValue]?
    /// The values of a card's `form`, each of its field's type, sent with the option that accepts it.
    public let content: [String: JSONValue]?
    enum CodingKeys: String, CodingKey { case text, attachments, comments, fields, content }
    public init(text: String? = nil, attachments: [String]? = nil, comments: [ActionComment]? = nil, fields: [String: JSONValue]? = nil, content: [String: JSONValue]? = nil) {
        self.text = text; self.attachments = attachments; self.comments = comments; self.fields = fields; self.content = content
    }
}

/// What a `dump`, a debugger or a `print` shows of an input: which parts it carries and how many,
/// never their text, which can be a key or a secret answer.
extension ActionInput: CustomReflectable, CustomStringConvertible, CustomDebugStringConvertible {
    public var customMirror: Mirror {
        Mirror(self, children: [
            "text": text == nil ? "none" : "redacted",
            "attachments": attachments?.count ?? 0,
            "comments": comments?.count ?? 0,
            "fields": fields.map { $0.keys.sorted() } ?? [],
            "content": content.map { $0.keys.sorted() } ?? [],
        ], displayStyle: .struct)
    }

    public var description: String {
        "ActionInput(text: \(text == nil ? "none" : "redacted"), attachments: \(attachments?.count ?? 0), comments: \(comments?.count ?? 0), "
            + "fields: \(fields.map { $0.keys.sorted() } ?? []), content: \(content.map { $0.keys.sorted() } ?? []))"
    }

    public var debugDescription: String { description }
}

public struct ActionComment: Codable, Equatable, Sendable {
    public let anchor: String
    public let text: String
    public let quote: String?
    public init(anchor: String, text: String, quote: String? = nil) { self.anchor = anchor; self.text = text; self.quote = quote }
}

public struct ActionRequest: Codable, Equatable, Sendable {
    public let protocolVersion: UInt32
    public let commandId: String
    public let dataEpoch: String
    public let client: ViewClient
    public let lang: String
    public let actionId: String
    public let optionId: String?
    public let input: ActionInput
    /// Whether the card it came from leaves the queue once the action is applied: the server's
    /// `resolves_card` on the action. It stays on this device and is never sent.
    public var resolvesItsCard = false
    enum CodingKeys: String, CodingKey {
        case protocolVersion = "protocol", commandId = "command_id", dataEpoch = "data_epoch", client, lang
        case actionId = "action_id", optionId = "option_id", input
    }
    public init(protocolVersion: UInt32 = ContractCodec.protocolVersion, commandId: String, dataEpoch: String, client: ViewClient, lang: String, actionId: String, optionId: String? = nil, input: ActionInput = ActionInput(), resolvesCard: Bool? = nil) {
        self.protocolVersion = protocolVersion; self.commandId = commandId; self.dataEpoch = dataEpoch; self.client = client
        self.lang = lang; self.actionId = actionId; self.optionId = optionId; self.input = input
        self.resolvesItsCard = resolvesCard ?? Self.resolvesOnAnOlderDaemon(actionId)
    }

    /// A daemon older than `resolves_card` does not say; it never turned a message into an answer,
    /// so everything but a message takes the card out.
    static func resolvesOnAnOlderDaemon(_ actionId: String) -> Bool {
        !["reply:", "msg:", "ask_pr:"].contains { actionId.hasPrefix($0) }
    }
}

/// An outcome added by a newer daemon reads as `changed`: the view is fetched again and shows what happened.
public enum ActionOutcomeKind: String, Codable, Equatable, Sendable, FallbackDecodable {
    case applied, noLongerAvailable = "no_longer_available", changed, rejected
    public static let fallback = ActionOutcomeKind.changed
}
public struct ActionResponse: Codable, Equatable, Sendable {
    public let protocolVersion: UInt32
    public let outcome: ActionOutcomeKind
    public let stamp: String?
    public let revision: UInt64?
    public let message: String?
    public let field: String?
    public let confirm: ActionConfirmation?
    /// What the action did, worded by the server for the person; absent from an older daemon.
    public let result: ActionResult?
    /// The open card that took the place of the answered one, when it is no longer available.
    public let replacedBy: String?
    enum CodingKeys: String, CodingKey { case protocolVersion = "protocol", outcome, stamp, revision, message, field, confirm, result, replacedBy = "replaced_by" }
}

/// What happened after an action, in the person's language: the same five kinds on every client.
public enum ActionResultKind: String, Codable, Equatable, Sendable {
    case done, started, refused, failed, changed
    /// A kind added by a newer daemon: read by the reply's outcome, with the server's title.
    case other

    public init(from decoder: any Decoder) throws {
        self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .other
    }
}

public struct ActionResult: Codable, Equatable, Sendable {
    public let kind: ActionResultKind
    public let title: String
    public let body: String?
    /// What to offer when the thing moved under the person: the same action, to go on anyway.
    public let next: Action?

    public init(kind: ActionResultKind, title: String, body: String? = nil, next: Action? = nil) {
        self.kind = kind; self.title = title; self.body = body; self.next = next
    }
}
public struct ActionConfirmation: Codable, Equatable, Sendable {
    public let actionId: String
    public let button: String
    enum CodingKeys: String, CodingKey { case actionId = "action_id", button }
}
