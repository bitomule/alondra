// implements: task-lists
// implements: app-resend
import AlondraContract
import AlondraFeed

/// The rows of a folded section the person unfolded, in the parts the Mac sent them, and the page
/// after them if there is one.
public struct SectionPage: Equatable, Sendable {
    public struct Part: Equatable, Sendable {
        let key: String
        let version: String
        let items: [ViewItem]
        let more: More?

        public init(key: String, version: String, items: [ViewItem], more: More?) {
            self.key = key
            self.version = version
            self.items = items
            self.more = more
        }
    }

    public private(set) var parts: [Part]
    /// The version of the list these rows were read for: with another one they are checked again.
    public private(set) var list: String
    public private(set) var items: [ViewItem]
    public var more: More? { parts.last?.more }
    public var rows: [Row] { items.compactMap { if case .row(let row) = $0 { row } else { nil } } }

    public init(parts: [Part], list: String) {
        self.parts = parts
        self.list = list
        items = parts.flatMap(\.items)
    }

    public init(items: [ViewItem], more: More?, list: String = "") {
        self.init(parts: [Part(key: "", version: "", items: items, more: more)], list: list)
    }

    public init(rows: [Row], more: More?, list: String = "") {
        self.init(items: rows.map(ViewItem.row), more: more, list: list)
    }
}

/// What to ask the Mac for an unfolded section: the page after the rows held, or every part of them
/// when the list changed, naming the version of each so one that stayed the same is not sent again.
struct SectionRead: Sendable {
    private let section: String
    private let first: String
    private let count: Int
    private let held: SectionPage?
    private let kept: [SectionPage.Part]
    private let list: String

    /// Nothing to ask when the rows held are the ones of this list and no more are `wanted`.
    init?(_ section: ViewSection, list: String, holding held: SectionPage?, wantingMore wanted: Bool) {
        let isCurrent = held?.list == list
        guard let first = isCurrent ? held?.more : section.more, !isCurrent || wanted else { return nil }
        self.section = section.id
        self.first = first.key
        self.held = held
        self.list = list
        kept = isCurrent ? held?.parts ?? [] : []
        count = isCurrent ? 1 : max(1, (held?.parts.count ?? 0) + (wanted ? 1 : 0))
    }

    /// Nil when the Mac no longer has the section.
    func callAsFunction(_ viewsClient: ViewsClient) async throws -> SectionPage? {
        var read: [SectionPage.Part] = []
        var next: String? = first
        while let key = next, read.count < count {
            let known = held?.parts.first { $0.key == key }
            switch try await viewsClient.load(ViewKey(rawValue: key), known?.version) {
            case .unchanged:
                guard let known else { return nil }
                read.append(known)
            case .document(let document):
                guard let sent = document.sections.first(where: { $0.id == section }) else { return nil }
                read.append(SectionPage.Part(key: key, version: document.version, items: sent.items, more: sent.more))
            }
            next = read.last?.more?.key
        }
        return SectionPage(parts: kept + read, list: list)
    }
}
