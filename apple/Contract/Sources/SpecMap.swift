// implements: spec-map-apps
import Foundation

/// How a node changed against what the project had: a symbol and a word, never only a colour.
public struct MapMark: Codable, Equatable, Sendable {
    public var change: SheetChange
    /// «+», «~», «−» or «·».
    public var symbol: String
    /// Already in the reader's language.
    public var word: String
    public init(change: SheetChange, symbol: String, word: String) { self.change = change; self.symbol = symbol; self.word = word }
}

public enum MapKind: String, Codable, Equatable, Sendable, FallbackDecodable {
    case summary, group, component, spec, scenario, decision, reference, file, other
    public static let fallback = MapKind.other
}

public struct MapFact: Codable, Equatable, Sendable {
    public var label: String
    public var value: String
    public var mark: MapMark?
    /// The node it leads to.
    public var node: String?
    public init(label: String, value: String, mark: MapMark? = nil, node: String? = nil) {
        self.label = label; self.value = value; self.mark = mark; self.node = node
    }
}

public struct MapLine: Codable, Equatable, Sendable {
    public var text: String
    public var detail: String?
    public var mark: MapMark?
    public var state: SheetLine?
    /// The node it leads to.
    public var node: String?
    public init(text: String, detail: String? = nil, mark: MapMark? = nil, state: SheetLine? = nil, node: String? = nil) {
        self.text = text; self.detail = detail; self.mark = mark; self.state = state; self.node = node
    }
}

public struct MapStep: Codable, Equatable, Sendable {
    public var text: String
    public var mark: MapMark?
    public var table: [[String]]
    public init(text: String, mark: MapMark? = nil, table: [[String]] = []) { self.text = text; self.mark = mark; self.table = table }
    private enum CodingKeys: String, CodingKey { case text, mark, table }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        text = try c.decode(String.self, forKey: .text)
        mark = try c.decodeIfPresent(MapMark.self, forKey: .mark)
        table = try c.decodeIfPresent([[String]].self, forKey: .table) ?? []
    }
}

/// What a lane held before the change, headed by `label`; `now` heads the steps it holds today.
public struct MapBefore: Codable, Equatable, Sendable {
    public var label: String
    public var now: String
    public var steps: [MapStep]
    public init(label: String, now: String, steps: [MapStep]) { self.label = label; self.now = now; self.steps = steps }
}

public struct MapLane: Codable, Equatable, Sendable {
    public var kind: SheetLaneKind
    public var label: String
    public var steps: [MapStep]
    public var before: MapBefore?
    public init(kind: SheetLaneKind, label: String, steps: [MapStep], before: MapBefore? = nil) {
        self.kind = kind; self.label = label; self.steps = steps; self.before = before
    }
}

/// A change the user asked of the agent on a node, waiting to be sent.
public struct MapRequestedChange: Codable, Equatable, Sendable {
    public var label: String
    public var text: String
    /// The passage it is on, or the title that is left of an element that is gone. A change on a node
    /// has none: it is on that node.
    public var about: String?
    /// The element it is about is no longer in the map.
    public var orphaned: Bool
    public var actions: [Action]
    public init(label: String, text: String, about: String? = nil, orphaned: Bool = false, actions: [Action] = []) {
        self.label = label; self.text = text; self.about = about; self.orphaned = orphaned; self.actions = actions
    }
    private enum CodingKeys: String, CodingKey { case label, text, about, orphaned, actions }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        label = try c.decode(String.self, forKey: .label); text = try c.decode(String.self, forKey: .text)
        about = try c.decodeIfPresent(String.self, forKey: .about)
        orphaned = try c.decodeIfPresent(Bool.self, forKey: .orphaned) ?? false
        actions = try c.decodeOfferedActions(forKey: .actions)
    }
}

public struct MapDiagram: Codable, Equatable, Sendable {
    public var title: String
    /// Mermaid.
    public var code: String
    public var mark: MapMark?
    /// Where a diagram the daemon draws comes from: «Generated from the specs».
    public var origin: String?
    /// The boxes and arrows of a diagram the daemon draws, one per line.
    public var list: [String]
    public init(title: String, code: String, mark: MapMark? = nil, origin: String? = nil, list: [String] = []) {
        self.title = title; self.code = code; self.mark = mark; self.origin = origin; self.list = list
    }
    private enum CodingKeys: String, CodingKey { case title, code, mark, origin, list }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        title = try c.decode(String.self, forKey: .title); code = try c.decode(String.self, forKey: .code)
        mark = try c.decodeIfPresent(MapMark.self, forKey: .mark)
        origin = try c.decodeIfPresent(String.self, forKey: .origin)
        list = try c.decodeIfPresent([String].self, forKey: .list) ?? []
    }
}

public enum MapBlock: Codable, Equatable, Sendable {
    case notice(text: String, tone: Tone, link: Link?)
    case facts([MapFact])
    /// Markdown a person reads as text.
    case text(String, mark: MapMark?)
    case diagram(MapDiagram)
    case mockup(SheetPart)
    case lines(label: String?, [MapLine])
    case steps([MapLane])
    /// The first row holds the columns.
    case table(label: String, rows: [[String]])
    case result(SheetResult)
    case requested(MapRequestedChange)
    /// A kind of block a newer daemon sent: the app asks to be updated to see it.
    case unsupported

    private enum CodingKeys: String, CodingKey { case type, text, tone, link, items, mark, part, label, lines, lanes, rows, result }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        switch try c.decode(String.self, forKey: .type) {
        case "notice":
            self = .notice(text: try c.decode(String.self, forKey: .text), tone: try c.decode(Tone.self, forKey: .tone), link: try c.decodeKnownIfPresent(Link.self, forKey: .link))
        case "facts": self = .facts(try c.decode([MapFact].self, forKey: .items))
        case "text": self = .text(try c.decode(String.self, forKey: .text), mark: try c.decodeIfPresent(MapMark.self, forKey: .mark))
        case "diagram": self = .diagram(try MapDiagram(from: decoder))
        case "mockup": self = .mockup(try c.decode(SheetPart.self, forKey: .part))
        case "lines": self = .lines(label: try c.decodeIfPresent(String.self, forKey: .label), try c.decode([MapLine].self, forKey: .lines))
        case "steps": self = .steps(try c.decode([MapLane].self, forKey: .lanes))
        case "table": self = .table(label: try c.decode(String.self, forKey: .label), rows: try c.decode([[String]].self, forKey: .rows))
        case "result": self = .result(try c.decode(SheetResult.self, forKey: .result))
        case "requested": self = .requested(try MapRequestedChange(from: decoder))
        default: self = .unsupported
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .notice(text, tone, link):
            try c.encode("notice", forKey: .type); try c.encode(text, forKey: .text); try c.encode(tone, forKey: .tone); try c.encodeIfPresent(link, forKey: .link)
        case let .facts(items): try c.encode("facts", forKey: .type); try c.encode(items, forKey: .items)
        case let .text(text, mark): try c.encode("text", forKey: .type); try c.encode(text, forKey: .text); try c.encodeIfPresent(mark, forKey: .mark)
        case let .diagram(diagram): try c.encode("diagram", forKey: .type); try diagram.encode(to: encoder)
        case let .mockup(part): try c.encode("mockup", forKey: .type); try c.encode(part, forKey: .part)
        case let .lines(label, lines): try c.encode("lines", forKey: .type); try c.encodeIfPresent(label, forKey: .label); try c.encode(lines, forKey: .lines)
        case let .steps(lanes): try c.encode("steps", forKey: .type); try c.encode(lanes, forKey: .lanes)
        case let .table(label, rows): try c.encode("table", forKey: .type); try c.encode(label, forKey: .label); try c.encode(rows, forKey: .rows)
        case let .result(result): try c.encode("result", forKey: .type); try c.encode(result, forKey: .result)
        case let .requested(change): try c.encode("requested", forKey: .type); try change.encode(to: encoder)
        case .unsupported: try c.encode("unsupported", forKey: .type)
        }
    }
}

/// The diff of a changed spec's file, worked out by the daemon.
public struct MapDiff: Codable, Equatable, Sendable {
    public enum Kind: String, Codable, Equatable, Sendable, FallbackDecodable {
        case added, removed, context
        /// Unchanged lines left out between two changes.
        case gap
        public static let fallback = Kind.context
    }

    public struct Line: Codable, Equatable, Sendable {
        public var kind: Kind
        /// «+», «−», a space or «⋯».
        public var symbol: String
        public var text: String
        public init(kind: Kind, symbol: String, text: String) { self.kind = kind; self.symbol = symbol; self.text = text }
    }

    public var label: String
    public var lines: [Line]
    public init(label: String, lines: [Line]) { self.label = label; self.lines = lines }
}

public struct MapNode: Codable, Equatable, Sendable, Identifiable {
    public var id: String
    public var parent: String?
    public var kind: MapKind
    public var title: String
    public var mark: MapMark?
    /// «3 scenarios».
    public var note: String?
    /// How a delivery validated it, or how many of its scenarios are in each state.
    public var state: SheetLine?
    /// Drawn open until the reader closes it.
    public var open: Bool
    public var blocks: [MapBlock]
    public var actions: [Action]
    public var diff: MapDiff?

    public init(id: String, parent: String? = nil, kind: MapKind, title: String, mark: MapMark? = nil, note: String? = nil, state: SheetLine? = nil,
                open: Bool = false, blocks: [MapBlock] = [], actions: [Action] = [], diff: MapDiff? = nil) {
        self.id = id; self.parent = parent; self.kind = kind; self.title = title; self.mark = mark; self.note = note; self.state = state
        self.open = open; self.blocks = blocks; self.actions = actions; self.diff = diff
    }

    private enum CodingKeys: String, CodingKey { case id, parent, kind, title, mark, note, state, open, blocks, actions, diff }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id); parent = try c.decodeIfPresent(String.self, forKey: .parent)
        kind = try c.decode(MapKind.self, forKey: .kind); title = try c.decode(String.self, forKey: .title)
        mark = try c.decodeIfPresent(MapMark.self, forKey: .mark); note = try c.decodeIfPresent(String.self, forKey: .note)
        state = try c.decodeIfPresent(SheetLine.self, forKey: .state); open = try c.decodeIfPresent(Bool.self, forKey: .open) ?? false
        blocks = try c.decodeIfPresent([MapBlock].self, forKey: .blocks) ?? []; actions = try c.decodeOfferedActions(forKey: .actions)
        diff = try c.decodeIfPresent(MapDiff.self, forKey: .diff)
    }
}

/// The specs of a task as one map: the daemon decides every count, word, mark, state and order; the
/// app draws it and moves through it, never asking for a node it already holds.
public struct SpecMap: Codable, Equatable, Sendable {
    /// Where the specs stand: «Plan waiting for approval».
    public var stage: String
    /// What the specs change, in one line.
    public var summary: String
    /// In the order a tree lists them; a node comes after its parent.
    public var nodes: [MapNode]
    /// The node the map opens on.
    public var selected: String
    /// What the whole map allows: ask for a change on any element, and send the ones waiting.
    public var actions: [Action]

    public init(stage: String, summary: String, nodes: [MapNode], selected: String, actions: [Action] = []) {
        self.stage = stage; self.summary = summary; self.nodes = nodes; self.selected = selected; self.actions = actions
    }

    private enum CodingKeys: String, CodingKey { case stage, summary, nodes, selected, actions }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        stage = try c.decode(String.self, forKey: .stage); summary = try c.decode(String.self, forKey: .summary)
        nodes = try c.decode([MapNode].self, forKey: .nodes); selected = try c.decode(String.self, forKey: .selected)
        actions = try c.decodeOfferedActions(forKey: .actions)
    }
}

public extension SpecMap {
    func node(_ id: String) -> MapNode? { nodes.first { $0.id == id } }

    /// Where the map starts.
    var summaryNode: MapNode? { nodes.first { $0.kind == .summary } }

    func children(of id: String) -> [MapNode] { nodes.filter { $0.parent == id } }

    /// From the root down to the parent of `id`.
    func ancestors(of id: String) -> [MapNode] {
        var chain: [MapNode] = []
        var seen: Set<String> = [id]
        var next = node(id)?.parent
        while let parent = next, seen.insert(parent).inserted, let found = node(parent) {
            chain.append(found)
            next = found.parent
        }
        return chain.reversed()
    }

    /// From the summary down to `id`, one screen each on the iPhone. A group is a heading of the
    /// summary, not a screen.
    func screens(to id: String) -> [MapNode] {
        let root = summaryNode
        let below = (ancestors(of: id) + [node(id)].compactMap(\.self)).filter { $0.kind != .group && $0.id != root?.id }
        return [root].compactMap(\.self) + below
    }

    /// «billing › Partial refunds»: the titles from the root down to `id`. The group of the
    /// components is left out: a component says by itself what it is.
    func path(to id: String) -> [String] {
        let chain = ancestors(of: id) + [node(id)].compactMap(\.self)
        let holdsComponent = chain.contains { $0.kind == .component }
        return chain.filter { !($0.kind == .group && holdsComponent) }.map(\.title)
    }

    /// The action of the whole map its daemon names `name`: `ask` for a change, `send` the waiting ones.
    func action(_ name: String) -> Action? { actions.first { $0.extra == name } }
}

public extension Action {
    /// What the daemon wrote after the revision in `<verb>:<subject>@<revision>~<extra>`.
    var extra: String? {
        guard let id, let tilde = id.firstIndex(of: "~") else { return nil }
        return String(id[id.index(after: tilde)...])
    }

    /// The same action whatever the revision it was offered at.
    var standing: String? {
        guard let id else { return nil }
        let head = id.prefix { $0 != "~" }
        guard let at = head.lastIndex(of: "@") else { return id }
        return String(head[..<at] + id[head.endIndex...])
    }
}

public extension ViewDocument {
    var specMap: SpecMap? {
        for case let .specMap(map) in sections.flatMap(\.items) { return map }
        return nil
    }
}
