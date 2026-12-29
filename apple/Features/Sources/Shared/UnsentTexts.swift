// implements: app-resend
import AlondraContract
import AlondraFeed
import ComposableArchitecture
import Foundation

/// What the person wrote on a card the Mac no longer has, so it is not lost: it goes to the card
/// that took its place once the queue lists it, and otherwise it stays to be copied until closed.
public struct UnsentTexts: Equatable, Sendable {
    public struct Item: Equatable, Sendable, Identifiable {
        /// The command that carried it.
        public let id: String
        public let text: String
    }

    /// Without a card to go to: shown until the person closes each one.
    public private(set) var items: [Item] = []
    /// On their way to the card that replaced theirs, by that card.
    private var moving: [String: [Item]] = [:]
    /// The answered cards whose text is kept here or was moved: the reply says so where the text is.
    private var cards: Set<String> = []

    public init() {}

    public func keeps(textOf card: String) -> Bool { cards.contains(card) }

    /// Keeps the text of an answer the Mac says is for a card it no longer has. False when there is none.
    mutating func keep(_ request: ActionRequest, _ reply: ActionResponse) -> Bool {
        guard OutcomeStyle.keepsText(request, reply), let card = request.writtenCard, let text = request.writtenText else { return false }
        cards.insert(card)
        let item = Item(id: request.commandId, text: text)
        if let next = reply.replacedBy, next != card { moving[next, default: []].append(item) } else { items.append(item) }
        return true
    }

    /// Keeps a text whose card left the queue before it came back.
    mutating func keep(_ text: String, of card: String, sentBy request: ActionRequest) {
        cards.insert(card)
        items.append(Item(id: request.commandId, text: text))
    }

    /// The texts whose new card the queue lists, each to be written on it.
    mutating func arrive(listed: [String]) -> [(card: String, item: Item)] {
        listed.compactMap { card in
            guard let items = moving.removeValue(forKey: card), let first = items.first else { return nil }
            return (card, Item(id: first.id, text: items.map(\.text).joined(separator: "\n\n")))
        }
    }

    /// The card they were going to no longer waits either.
    mutating func strand(_ card: String) {
        items += moving.removeValue(forKey: card) ?? []
    }

    mutating func close(_ id: String) {
        items.removeAll { $0.id == id }
    }

    /// A queue without the card a text was going to: that card may still be on its way, or gone too.
    func checkDestinations<Action>(
        notIn listed: Set<String>, viewsClient: ViewsClient, cancelID: (String) -> some Hashable & Sendable,
        gone: @escaping @Sendable (String) -> Action
    ) -> Effect<Action> {
        .merge(moving.keys.filter { !listed.contains($0) }.sorted().map { card in
            .run { send in
                if await viewsClient.waits(card) == false { await send(gone(card)) }
            }
            .cancellable(id: cancelID(card), cancelInFlight: true)
        })
    }

    /// What a card's field holds once the text moves to it, without losing what was already there.
    public static func adding(_ text: String, to written: String) -> String {
        written.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || written == text ? text : written + "\n\n" + text
    }
}

extension ViewsClient {
    /// Whether a card still waits for the person; nil when the Mac could not say.
    func waits(_ card: String) async -> Bool? {
        do {
            guard case .document(let document) = try await load(.card(card), nil) else { return nil }
            return document.settledNotice == nil
        } catch ViewsClientError.missingView { return false }
        catch { return nil }
    }
}

/// What the person wrote on a card whose answer did not go, and the command that carried it.
public struct ReturnedText: Equatable, Sendable {
    public let id: String
    public let text: String

    public init(id: String, text: String) { self.id = id; self.text = text }

    init?(_ request: ActionRequest) {
        guard let text = request.writtenText else { return nil }
        self.init(id: request.commandId, text: text)
    }
}

extension ActionRequest {
    /// The card that has to get the words back when the answer does not go.
    var cardOfItsText: String? { writtenText == nil ? nil : writtenCard }
}
