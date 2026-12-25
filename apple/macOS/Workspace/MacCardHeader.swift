// implements: card-reading
import AlondraContract
import AlondraDesign
import SwiftUI

/// The top of a Mac card: its kind as the server names it, in its colour, and its state.
struct MacCardHeader: View {
    let card: Card

    private var tint: Color { MacCardPalette.kind(card.kind) }

    private var sender: String {
        [card.origin, card.timestamps.first.flatMap { relativeSince($0.at) }].compactMap { $0 }.joined(separator: " · ")
    }

    var body: some View {
        HStack(spacing: 8) {
            Circle().fill(tint).frame(width: 8, height: 8)
            if let eyebrow = card.eyebrow {
                Text(eyebrow.text).font(.caption.weight(.bold)).kerning(1).textCase(.uppercase).foregroundStyle(tint)
            }
            Text(verbatim: sender).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            Spacer(minLength: 8)
            if let state = card.state {
                Text(state.text).font(.caption).foregroundStyle(MacCardPalette.tone(state.tone)).lineLimit(1)
            }
        }
    }
}
