// implements: phone-connection
import AlondraDesign
import AlondraFeatures
import SwiftUI

/// The connection line under the title of an opened card, which has no summary of its own to show
/// once its data is current.
struct SavedCardLine: View {
    @Environment(\.connectionState) private var connection
    @Environment(\.savedSince) private var savedSince

    var body: some View {
        ConnectionLine(ConnectionIndicators(connection, hasSavedData: true, savedSince: savedSince).line, alert: Palette.rose) {
            EmptyView()
        }
        .font(.subheadline.weight(.medium))
    }
}

/// What a card the Mac has not confirmed says loses its colour and fades. Its buttons keep theirs,
/// because they work as always: the Mac decides whether a card answered meanwhile was still waiting.
private struct SavedDataLook: ViewModifier {
    @Environment(\.connectionState) private var connection
    @Environment(\.savedSince) private var savedSince
    let fades: Bool

    func body(content: Content) -> some View {
        let saved = ConnectionIndicators(connection, hasSavedData: true, savedSince: savedSince).showsSavedData
        content
            .saturation(saved ? 0 : 1)
            .opacity(saved && fades ? 0.8 : 1)
            .animation(.smooth, value: saved)
    }
}

extension View {
    /// `fades` is false for a card's own surface, which must keep hiding the cards behind it.
    func mutedWhileSaved(fades: Bool = true) -> some View { modifier(SavedDataLook(fades: fades)) }
}
