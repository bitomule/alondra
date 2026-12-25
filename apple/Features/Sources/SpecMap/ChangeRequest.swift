// implements: spec-map-apps
import AlondraContract
import Foundation

/// A change asked of the agent that waits to be sent, as the bar, its list and its node show it.
public struct ChangeRequest: Equatable, Sendable, Identifiable {
    /// What a change is about.
    public enum Subject: Equatable, Sendable {
        case node(String)
        case passage(String)
        /// The element it was about is no longer in the map; only its title is left.
        case gone(String)

        static let passagePrefix = "passage:"
        static let passageLength = 200

        /// A passage of the card's text is named by its first characters.
        public static func passage(quoting text: String) -> Self {
            .passage(String(text.trimmingCharacters(in: .whitespacesAndNewlines).prefix(passageLength)))
        }

        /// How the daemon names it.
        var element: String {
            switch self {
            case .node(let id): id
            case .passage(let text): Self.passagePrefix + text
            case .gone(let title): title
            }
        }
    }

    /// The daemon's id of the change, or the command that asks for it while the daemon has not answered.
    public var id: String
    public var subject: Subject
    public var text: String
    /// The daemon holds it as it is shown.
    public var confirmed: Bool
}

public extension SpecMap {
    /// «billing › Partial refunds», or the passage or the title that is left of what is gone.
    func about(_ subject: ChangeRequest.Subject) -> String {
        switch subject {
        case .node(let id): path(to: id).joined(separator: " › ")
        case .passage(let text), .gone(let text): text
        }
    }
}

extension SpecMap {
    /// What the daemon calls it in its own list.
    func title(of subject: ChangeRequest.Subject) -> String {
        if case .node(let id) = subject { node(id)?.title ?? id } else { about(subject) }
    }

    /// The changes the daemon says wait to be sent, in the order it lists their nodes. A passage and
    /// an element that is gone have no node: the daemon puts them on the summary, whose lines say
    /// what each is about.
    var requests: [ChangeRequest] {
        var unplaced = summaryNode?.blocks.flatMap { block -> [MapLine] in
            if case .lines(_, let lines) = block { lines.filter { $0.node == nil && $0.detail != nil } } else { [] }
        } ?? []
        return nodes.flatMap { node in
            node.blocks.compactMap { block -> ChangeRequest? in
                guard case .requested(let change) = block, let id = change.id else { return nil }
                let line = node.kind == .summary
                    ? unplaced.firstIndex { change.orphaned ? $0.detail?.hasSuffix(change.text) == true : $0.detail == change.text }
                    : nil
                let subject: ChangeRequest.Subject = switch line.map({ unplaced.remove(at: $0).text }) {
                case .some(let title): change.orphaned ? .gone(title) : .passage(title)
                case nil: .node(node.id)
                }
                return ChangeRequest(id: id, subject: subject, text: change.text, confirmed: true)
            }
        }
    }

    /// The daemon's action on the waiting change `id`.
    func requestAction(_ kind: RequestActionKind, on id: String) -> WireAction? {
        for case .requested(let change) in nodes.flatMap(\.blocks) where change.id == id {
            return change.actions.first { $0.extra == kind.rawValue + id }
        }
        return nil
    }
}

enum RequestActionKind: String {
    case edit = "edit-", remove = "rm-"
}

private extension MapRequestedChange {
    var id: String? {
        actions.lazy.compactMap(\.extra).compactMap { extra in
            [RequestActionKind.edit, .remove].first { extra.hasPrefix($0.rawValue) }.map { String(extra.dropFirst($0.rawValue.count)) }
        }.first
    }
}
