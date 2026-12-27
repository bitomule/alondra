// implements: spec-map-apps
import AlondraContract
import Foundation

/// What the person did with the changes they ask of the agent that the Mac has not confirmed yet.
/// The screens draw the daemon's list through it, so each shows at once; one the Mac refuses goes
/// back to what the daemon holds.
public struct ChangeRequests: Equatable, Sendable {
    public enum Operation: Equatable, Sendable {
        /// `known` are the changes the daemon already held when it was asked for.
        case ask(ChangeRequest.Subject, title: String, text: String, known: Set<String>)
        case edit(String, text: String)
        case remove(String)
        case send
        /// An option of an action of a node, such as the level of the specs.
        case choose(actionID: String, optionID: String)

        /// The change it is made on; two on the same one go in order.
        var target: String? {
            switch self {
            case .edit(let id, _), .remove(let id): id
            case .ask, .send, .choose: nil
            }
        }
    }

    public enum Phase: Equatable, Sendable {
        /// Not sent yet: something before it has to be answered first.
        case waiting
        case sending(ActionRequest)
        /// The daemon did it; the map on screen is still the one from before, of this version.
        case applied(shown: String?)
    }

    public struct Pending: Equatable, Sendable, Identifiable {
        public let id: String
        public var operation: Operation
        public var phase = Phase.waiting
    }

    public private(set) var pending: [Pending] = []

    public init() {}

    /// Nothing is waiting for the daemon's answer.
    public var isSettled: Bool { pending.isEmpty }

    public mutating func add(_ operation: Operation, id: String) {
        pending.append(Pending(id: id, operation: operation))
    }

    /// The change `id` reads `text` from now on. One the daemon has not been asked for yet is only rewritten.
    public mutating func rewrite(_ id: String, text: String, commandID: String) {
        if let index = pending.firstIndex(where: { $0.id == id && $0.phase == .waiting }),
           case .ask(let subject, let title, _, let known) = pending[index].operation {
            pending[index].operation = .ask(subject, title: title, text: text, known: known)
        } else {
            add(.edit(id, text: text), id: commandID)
        }
    }

    public mutating func remove(_ id: String, commandID: String) {
        if let index = pending.firstIndex(where: { $0.id == id && $0.phase == .waiting }) {
            pending.remove(at: index)
            pending.removeAll { $0.operation.target == id }
        } else {
            add(.remove(id), id: commandID)
        }
    }

    /// Every change that waits to be sent, as it will be once the daemon answers.
    public func shown(in map: SpecMap) -> [ChangeRequest] {
        guard !pending.contains(where: { $0.operation == .send }) else { return [] }
        var shown = map.requests
        for item in pending {
            switch item.operation {
            case .ask(let subject, _, let text, _):
                if landed(item, in: map) == nil { shown.append(ChangeRequest(id: item.id, subject: subject, text: text, confirmed: false)) }
            case .edit(let id, let text):
                guard let index = shown.firstIndex(where: { $0.id == id }) else { continue }
                shown[index].text = text
                shown[index].confirmed = false
            case .remove(let id): shown.removeAll { $0.id == id }
            case .send, .choose: break
            }
        }
        return shown
    }

    /// The ones that can go out now. The Mac is asked for the changes on different elements side by
    /// side; sending them waits for every answer, and nothing passes it.
    func ready(in map: SpecMap) -> [(item: Pending, action: WireAction)] {
        var ready: [(Pending, WireAction)] = []
        for (index, item) in pending.enumerated() {
            let before = pending[..<index]
            guard !before.contains(where: { $0.operation == .send }) else { break }
            guard item.phase == .waiting, !before.contains(where: { $0.id == item.operation.target || ($0.operation.target != nil && $0.operation.target == item.operation.target) }) else { continue }
            if item.operation == .send, !before.isEmpty { break }
            guard let action = action(for: item.operation, in: map) else { continue }
            ready.append((item, action))
        }
        return ready
    }

    private func action(for operation: Operation, in map: SpecMap) -> WireAction? {
        switch operation {
        case .ask: map.action("ask")
        case .edit(let id, _): map.requestAction(.edit, on: id)
        case .remove(let id): map.requestAction(.remove, on: id)
        case .send: map.action("send")
        case .choose(let actionID, _): map.nodes.lazy.flatMap(\.actions).first { $0.id == actionID }
        }
    }

    mutating func sending(_ request: ActionRequest, id: String) {
        guard let index = pending.firstIndex(where: { $0.id == id }) else { return }
        pending[index].phase = .sending(request)
    }

    mutating func applied(_ id: String, shown version: String?) {
        guard let index = pending.firstIndex(where: { $0.id == id }) else { return }
        pending[index].phase = .applied(shown: version)
    }

    /// The daemon did it, and there is no map to look for it in.
    mutating func forget(_ id: String) { pending.removeAll { $0.id == id } }

    /// Takes out what the daemon refused, and whatever was to follow it.
    @discardableResult
    mutating func refuse(_ id: String) -> Operation? {
        guard let index = pending.firstIndex(where: { $0.id == id }) else { return nil }
        let refused = pending.remove(at: index).operation
        pending.removeAll { $0.operation.target == id || $0.operation == .send }
        return refused
    }

    /// A map arrived: whatever it holds of what the daemon already did is the daemon's word from now
    /// on. `asked` says it was asked for after the answer, so it holds it whatever its version is.
    mutating func reconcile(with map: SpecMap, version: String?, asked: Set<String> = []) {
        for item in pending {
            guard case .applied(let shown) = item.phase, asked.contains(item.id) || shown != version else { continue }
            let held = landed(item, in: map)
            pending.removeAll { $0.id == item.id }
            guard case .ask = item.operation else { continue }
            for index in pending.indices where pending[index].operation.target == item.id {
                switch pending[index].operation {
                case .edit(_, let text): pending[index].operation = .edit(held ?? item.id, text: text)
                case .remove: pending[index].operation = .remove(held ?? item.id)
                case .ask, .send, .choose: break
                }
            }
        }
        dropImpossible(in: map)
    }

    /// Takes out what the map no longer allows and nothing before it can make possible again.
    private mutating func dropImpossible(in map: SpecMap) {
        while let index = pending.indices.first(where: { index in
            let item = pending[index], before = pending[..<index]
            let mayBecomePossible = item.operation == .send ? !before.isEmpty : before.contains { $0.id == item.operation.target }
            return item.phase == .waiting && !mayBecomePossible && action(for: item.operation, in: map) == nil
        }) { pending.remove(at: index) }
    }

    /// The change of the daemon that `item` asked for, once its map holds it.
    private func landed(_ item: Pending, in map: SpecMap) -> String? {
        guard case .ask(let subject, _, let text, let known) = item.operation else { return nil }
        return map.requests.first { !known.contains($0.id) && $0.subject == subject && $0.text == text }?.id
    }
}
