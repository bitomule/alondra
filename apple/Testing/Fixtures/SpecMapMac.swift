// implements: spec-map-apps
import AlondraContract
import AlondraFeed
import ComposableArchitecture
import Foundation

/// A Mac with a task of a Probata project. It serves a card and the map it opens as the daemon renders
/// them, starting from the daemon's own examples, keeps the changes asked for on them, and can hold
/// its answers or refuse them.
final class SpecMapMac: @unchecked Sendable {
    enum View: CaseIterable {
        case plan, delivery, change, decision
        /// The specs of a task whose plan was approved: a map without a card.
        case task

        var card: String? {
            switch self {
            case .plan: "card-plan-spec-map"
            case .delivery: "card-delivery-spec-map"
            case .change: "card-change-spec-map"
            case .decision: "card-decision-spec-map"
            case .task: nil
            }
        }
        var map: String {
            switch self {
            case .plan: "task-specs-spec-map-plan"
            case .delivery: "task-specs-spec-map-delivery"
            case .change: "task-specs-spec-map-change"
            case .decision: "task-specs-spec-map-decision"
            case .task: "task-specs-spec-map"
            }
        }
    }
    /// The button that takes the card as good.
    enum Taking { case approve, done, merge }

    struct Request: Equatable {
        var id: String
        var element: String
        var title: String
        var text: String
    }

    static let passage = "Point 2: keep the ledger in sync"
    static let partial = "spec:billing/partial-refunds"
    static let atOnce = "scenario:billing/partial-refunds/at-once"
    static let refunds = "spec:billing/refunds"
    static let part = "scenario:billing/partial-refunds/part"
    static let full = "scenario:billing/refunds/full"
    static let decision = "decision:billing/never-exceeds"
    /// On a spec, on a decision and on a passage of the plan.
    static let three = [
        Request(id: "c1", element: partial, title: "Partial refunds", text: "Say who can ask for one"),
        Request(id: "c2", element: decision, title: "A refund never exceeds what is left", text: "Name the fees too"),
        Request(id: "c3", element: "passage:" + passage, title: passage, text: "Split this point in two"),
    ]

    private typealias Object = [String: Any]
    private let lock = NSRecursiveLock()
    private let spanish: Bool
    private let taking: Taking?
    private let illustrated: Bool
    private let invented: Bool
    private let cardBase: Object?
    private let mapBase: Object
    private let cardExample: Object
    private let mapExample: Object
    private var waiting: [Request]
    private var asked = 0
    private var revision = 1
    private var takesRequests: Bool
    private var gone: Set<String> = []
    private var titles: [String: String] = [:]
    private var selected: String?
    private var actions: [ActionRequest] = []
    private var loadCount = 0
    private var gate: Gate?
    private var refusal: String?
    private var hidesMap = false
    private var namesKeys = false

    /// `illustrated` gives the diagram its author cited something to say and its two mockups an image that can be fetched.
    /// `invented` tells it all in the words of the gallery's shop.
    init(_ view: View = .plan, spanish: Bool = false, taking: Taking? = nil, requests: [Request] = [], illustrated: Bool = false, invented: Bool = false) throws {
        let suffix = spanish ? "-es" : ""
        cardExample = try Self.read("card-plan-spec-map" + suffix)
        mapExample = try Self.read(View.plan.map + suffix)
        cardBase = try view.card.map { try Self.read($0 + suffix) }
        mapBase = try Self.read(view.map + suffix)
        self.spanish = spanish
        self.illustrated = illustrated
        self.invented = invented
        self.taking = view == .plan ? .approve : taking
        takesRequests = [.plan, .delivery].contains(view)
        waiting = requests
        asked = requests.count
    }

    // MARK: What happens on the Mac

    var sent: [ActionRequest] { lock.withLock { actions } }
    var loads: Int { lock.withLock { loadCount } }
    var requests: [Request] { lock.withLock { waiting } }

    /// Answers wait until `release`.
    func hold() { lock.withLock { gate = Gate() } }
    func release() async { await lock.withLock { let held = gate; gate = nil; return held }?.open() }
    func refuse(_ message: String?) { lock.withLock { refusal = message } }
    /// The agent sends another version of its specs, without `nodes` and what hangs from them.
    func drop(_ nodes: String...) { change { gone.formUnion(nodes) } }
    func rename(_ node: String, _ title: String) { change { titles[node] = title } }
    /// The daemon opens the map on `node`.
    func select(_ node: String) { change { selected = node } }
    /// The map cannot be read, though the card can.
    func hideMap(_ hidden: Bool) { lock.withLock { hidesMap = hidden } }
    var isMapHidden: Bool { lock.withLock { hidesMap } }
    /// Whoever reads has a keyboard: the line about unsent changes names the key that sends them.
    func nameKeys() { lock.withLock { namesKeys = true } }
    /// The card is answered: nothing more is asked on it.
    func close() { change { takesRequests = false } }

    private func change(_ edit: () -> Void) { lock.withLock { edit(); revision += 1 } }

    func serve(_ dependencies: inout DependencyValues) {
        dependencies.viewsClient.load = { [self] key, _ in .document(try document(key)) }
        dependencies.viewsClient.observe = { [self] key in
            AsyncThrowingStream { continuation in
                do { continuation.yield(.document(try document(key))) } catch { continuation.finish(throwing: error) }
            }
        }
        dependencies.viewsClient.openScreen = { _, _ in }
        dependencies.viewsClient.closeScreen = { _ in }
        dependencies.viewsClient.perform = { [self] request in
            let held = lock.withLock { actions.append(request); return gate }
            await held?.wait()
            if let refusal = lock.withLock({ refusal }) { return try Responses.rejected(refusal) }
            lock.withLock { apply(request) }
            return try Responses.applied()
        }
    }

    private func document(_ key: ViewKey) throws -> ViewDocument {
        lock.withLock { loadCount += 1 }
        if key == mapKey {
            if isMapHidden { throw URLError(.notConnectedToInternet) }
            return try map()
        }
        guard let card = try card(), card.key == key.rawValue else { throw ViewsClientError.missingView }
        return card
    }

    private func apply(_ request: ActionRequest) {
        guard let extra = request.actionId.split(separator: "~", maxSplits: 1).last.map(String.init) else { return }
        change {
            switch extra {
            case "ask":
                asked += 1
                waiting.append(Request(id: "c\(asked)", element: request.field("element"), title: request.field("title"), text: request.input.text ?? ""))
            case "send":
                waiting = []
                takesRequests = false
            case let edit where edit.hasPrefix("edit-"):
                for index in waiting.indices where waiting[index].id == edit.dropFirst("edit-".count) { waiting[index].text = request.input.text ?? "" }
            case let remove where remove.hasPrefix("rm-"):
                waiting.removeAll { $0.id == remove.dropFirst("rm-".count) }
            default: break
            }
        }
    }

    // MARK: The views, as the daemon renders them

    var mapKey: ViewKey { ViewKey(rawValue: mapBase["key"] as? String ?? "") }
    func card() throws -> ViewDocument? { try cardBase.map(rendered) }
    func map() throws -> ViewDocument { try rendered(mapBase) }

    /// Every diagram of the maps. A screen shows the code of one until it is laid out, so a test lays them out before.
    static func diagrams(invented: Bool = false) throws -> Set<String> {
        var codes: Set<String> = []
        for view in View.allCases {
            for (spanish, illustrated) in [(false, false), (false, true), (true, false), (true, true)] {
                let map = try SpecMapMac(view, spanish: spanish, illustrated: illustrated, invented: invented).map().specMap
                for case let .diagram(diagram) in map?.nodes.flatMap(\.blocks) ?? [] { codes.insert(diagram.code) }
            }
        }
        return codes
    }

    private func rendered(_ base: Object) throws -> ViewDocument {
        try lock.withLock {
            var object = base
            object["version"] = "v\(revision)"
            object["sections"] = sections(of: base)
            let told = invented ? SpecMapGallery.tell(object, spanish: spanish) : object
            let json = String(decoding: try JSONSerialization.data(withJSONObject: told), as: UTF8.self)
                .replacingOccurrences(of: "requested_change:t-1@1~", with: "requested_change:t-1@\(revision)~")
            return try ContractCodec.decode(ViewDocument.self, from: Data(json.utf8))
        }
    }

    private func sections(of base: Object) -> [Object] {
        Self.list(base["sections"]).compactMap { section -> Object? in
            var section = section
            if section["id"] as? String == "requests" {
                guard takesRequests else { return nil }
                section["items"] = requestItems()
                return section
            }
            section["items"] = Self.list(section["items"]).map { item in
                switch item["type"] as? String {
                case "spec_map": map(item)
                case "card": card(item)
                default: item
                }
            }
            return section
        }
    }

    /// What the card says and offers of the changes asked for.
    private func requestItems() -> [Object] {
        let actions = askActions() + (waiting.isEmpty ? [] : [sendAction()])
        let sends = waiting.count == 1 ? (spanish ? "s lo envía" : "s sends it") : (spanish ? "s los envía" : "s sends them")
        return [["type": "actions", "actions": actions]]
            + (waiting.isEmpty ? [] : [["type": "notice", "tone": "info", "text": unsent + (namesKeys ? " · \(sends)" : "")]])
    }

    private func map(_ item: Object) -> Object {
        var map = item
        let words = (map["summary"] as? String ?? "").components(separatedBy: " · ").filter { !$0.contains(spanish ? "sin enviar" : "not sent") }
        var nodes = Self.list(map["nodes"]).filter { !isGone($0) }.map(stripped)
        let present = Set(nodes.compactMap { $0["id"] as? String })
        for request in waiting where present.contains(request.element) {
            guard let index = nodes.firstIndex(where: { $0["id"] as? String == request.element }) else { continue }
            let blocks = Self.list(nodes[index]["blocks"])
            let isFirst = !blocks.contains { $0["type"] as? String == "requested" }
            nodes[index]["blocks"] = blocks + [block(request, label: spanish ? "Tu petición" : "Your request", orphaned: false, withKeys: isFirst)]
        }
        if !waiting.isEmpty, let summary = nodes.firstIndex(where: { $0["kind"] as? String == "summary" }) {
            nodes[summary]["blocks"] = Self.list(nodes[summary]["blocks"]) + listed(present)
        }
        map["nodes"] = nodes
        if let selected { map["selected"] = selected }
        map["actions"] = takesRequests ? askActions() + (waiting.isEmpty ? [] : [sendAction()]) : []
        map["summary"] = (words + (waiting.isEmpty ? [] : [unsent])).joined(separator: " · ")
        return map
    }

    private func isGone(_ node: Object) -> Bool {
        [node["id"], node["parent"]].contains { ($0 as? String).map(gone.contains) == true }
    }

    /// A node without anything about the requests of the example.
    private func stripped(_ node: Object) -> Object {
        var node = node
        let lists = ["Requested changes", "In the plan", "Cambios pedidos", "En el plan"]
        node["blocks"] = Self.list(node["blocks"]).filter { block in
            block["type"] as? String != "requested" && !lists.contains(block["label"] as? String ?? "")
        }.map { block -> Object in
            var block = block
            if block["type"] as? String == "lines" { block["lines"] = Self.list(block["lines"]).filter { !gone.contains($0["node"] as? String ?? "") } }
            return block
        }
        if illustrated { node["blocks"] = illustrate(node) }
        if let title = titles[node["id"] as? String ?? ""] { node["title"] = title }
        if !takesRequests { node["actions"] = [Object]() }
        return node
    }

    /// Diagrams no app draws, each with the words over its list in a language.
    static let undrawable: [(language: String, code: String, words: String)] = {
        let large = "flowchart LR\n" + (0...120).map { "  n\($0) --> n\($0 + 1)" }.joined(separator: "\n")
        return [
            ("en", large, "Diagram too large to draw here"), ("es", large, "Diagrama demasiado grande para dibujarlo aquí"),
            ("en", "flowchart LR\n  a -->", "This diagram can't be drawn here"), ("es", "flowchart LR\n  a -->", "Este diagrama no se puede dibujar aquí"),
        ]
    }()

    static let mockups = ["1a", "2b"].map { "/files?path=files/images/\(String(repeating: $0, count: 32)).png" }
    private static let diagram = "flowchart LR\n  Ask[Refund asked] --> Check{Anything left?}\n  Check -->|yes| Pay[Pay it back]\n  Check -->|no| Refuse[Refuse it]"

    /// Read from top to bottom, it fits the width of a phone.
    private static let uprightDiagram = diagram.replacingOccurrences(of: "flowchart LR", with: "flowchart TD")

    private func illustrate(_ node: Object) -> [Object] {
        func mockup(_ url: String, _ block: Object) -> Object {
            var block = block
            var part = block["part"] as? Object ?? [:]
            var picture = part["picture"] as? Object ?? [:]
            picture["url"] = url
            part["picture"] = picture
            block["part"] = part
            return block
        }
        let blocks = Self.list(node["blocks"]).map { block -> Object in
            switch block["type"] as? String {
            case "diagram" where block["origin"] == nil: block.merging(["code": invented ? Self.uprightDiagram : Self.diagram]) { _, new in new }
            case "mockup": mockup(Self.mockups[0], block)
            default: block
            }
        }
        guard node["id"] as? String == Self.atOnce else { return blocks }
        let second = exampleNodes().flatMap { Self.list($0["blocks"]) }.first { $0["type"] as? String == "mockup" }
        return blocks + (second.map { [mockup(Self.mockups[1], $0)] } ?? [])
    }

    private func isOrphaned(_ request: Request, _ present: Set<String>) -> Bool {
        !request.element.hasPrefix("passage:") && !present.contains(request.element)
    }

    private func listed(_ present: Set<String>) -> [Object] {
        func lines(_ requests: [Request]) -> [Object] {
            requests.map { request in
                let orphaned = isOrphaned(request, present)
                var line: Object = ["text": request.title, "detail": (orphaned ? spanish ? "su elemento ya no está · " : "its element is gone · " : "") + request.text]
                if present.contains(request.element) { line["node"] = request.element }
                return line
            }
        }
        let passages = waiting.filter { $0.element.hasPrefix("passage:") }, elements = waiting.filter { !$0.element.hasPrefix("passage:") }
        var blocks: [Object] = []
        if !elements.isEmpty { blocks.append(["type": "lines", "label": spanish ? "Cambios pedidos" : "Requested changes", "lines": lines(elements)]) }
        if !passages.isEmpty { blocks.append(["type": "lines", "label": spanish ? "En el plan" : "In the plan", "lines": lines(passages)]) }
        return blocks + waiting.filter { !present.contains($0.element) }.enumerated().map { index, request in
            block(request, label: "\(spanish ? "Tu petición" : "Your request") · \(request.title)", about: request.title, orphaned: isOrphaned(request, present), withKeys: index == 0)
        }
    }

    private func block(_ request: Request, label: String, about: String? = nil, orphaned: Bool, withKeys: Bool) -> Object {
        let templates = exampleNodes().flatMap { Self.list($0["blocks"]) }.first { $0["type"] as? String == "requested" }.map { Self.list($0["actions"]) } ?? []
        let actions = zip(templates, ["edit-", "rm-"]).map { template, kind -> Object in
            var action = template
            action["id"] = "requested_change:t-1@1~\(kind)\(request.id)"
            if !withKeys { action["key"] = nil }
            return action
        }
        var block: Object = ["type": "requested", "label": label, "text": request.text, "actions": takesRequests ? actions : []]
        if let about { block["about"] = about }
        if orphaned { block["orphaned"] = true }
        return block
    }

    private func exampleMap() -> Object { Self.list(mapExample["sections"]).flatMap { Self.list($0["items"]) }.first { $0["type"] as? String == "spec_map" } ?? [:] }
    private func exampleNodes() -> [Object] { Self.list(exampleMap()["nodes"]) }
    private func mapAction(_ name: String) -> Object? { Self.list(exampleMap()["actions"]).first { ($0["id"] as? String)?.hasSuffix("~" + name) == true } }
    private func askActions() -> [Object] { [mapAction("ask")].compactMap(\.self) }
    private func sendAction() -> Object {
        var send = mapAction("send") ?? [:]
        var confirm = send["confirm"] as? Object ?? [:]
        let n = waiting.count
        confirm["title"] = spanish
            ? n == 1 ? "¿Enviar el cambio pedido al agente?" : "¿Enviar los \(n) cambios pedidos al agente?"
            : n == 1 ? "Send the requested change to the agent?" : "Send the \(n) requested changes to the agent?"
        send["confirm"] = confirm
        return send
    }

    private var unsent: String { count(spanish ? ("cambio pedido sin enviar", "cambios pedidos sin enviar") : ("requested change not sent", "requested changes not sent")) }
    private func count(_ words: (one: String, many: String)) -> String { "\(waiting.count) \(waiting.count == 1 ? words.one : words.many)" }

    /// The card with the button that takes it as good, which asks first while requests wait.
    private func card(_ item: Object) -> Object {
        var card = item
        guard let taking else { return card }
        guard takesRequests else {
            card["actions"] = Self.list(card["actions"]).filter { ($0["id"] as? String ?? "").isEmpty }
            card["reply"] = nil
            return card
        }
        var button = Self.list(Self.list(cardExample["sections"]).flatMap { Self.list($0["items"]) }.first { $0["type"] as? String == "card" }?["actions"]).first ?? [:]
        let others = Self.list(card["actions"]).filter { ($0["id"] as? String ?? "").isEmpty }
        let (id, label, send, drop, dropID): (String, String, String, String, String) = switch taking {
        case .approve: ("accept:i-1@1", spanish ? "Aprobar" : "Approve", spanish ? "Enviarlos en vez de aprobar" : "Send them instead of approving", spanish ? "Aprobar y descartarlos" : "Approve and drop them", "drop")
        case .done: ("accept:i-3@1", spanish ? "Dar por hecha" : "Mark as done", spanish ? "Enviarlos en vez de darla por hecha" : "Send them instead of marking it done", spanish ? "Darla por hecha y descartarlos" : "Mark as done and drop them", "drop")
        case .merge: ("merge:i-3@1~abcdef12", spanish ? "Squash y merge" : "Squash and merge", spanish ? "Enviarlos en vez de hacer merge" : "Send them instead of merging", spanish ? "Hacer merge y descartarlos" : "Merge and drop them", "drop_squash")
        }
        button["id"] = id
        button["label"] = label
        if waiting.isEmpty {
            button["presentation"] = "button"
            button["options"] = nil
            button["description"] = nil
            if taking == .merge { button["option_id"] = "squash" }
        } else {
            button["description"] = (spanish ? "Tienes " : "You have ") + unsent
            button["options"] = zip(Self.list(button["options"]), [("send", send), (dropID, drop)]).map { template, words -> Object in
                var option = template
                option["id"] = words.0
                option["label"] = words.1
                return option
            }
        }
        card["actions"] = [button] + others
        return card
    }

    private static func list(_ value: Any?) -> [Object] { value as? [Object] ?? [] }

    private static func read(_ name: String) throws -> Object {
        let environment = ProcessInfo.processInfo.environment
        let url = URL(fileURLWithPath: environment["TEST_SRCDIR"] ?? "").appendingPathComponent("\(environment["TEST_WORKSPACE"] ?? "_main")/fixtures/views/cards/\(name).json")
        guard let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? Object else { throw CocoaError(.fileReadCorruptFile) }
        return object
    }
}

private extension ActionRequest {
    func field(_ name: String) -> String {
        if case .string(let value)? = input.fields?[name] { value } else { "" }
    }
}
