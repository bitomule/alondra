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

private struct ShowsSavedData: DynamicProperty {
    @Environment(\.connectionState) private var connection
    @Environment(\.savedSince) private var savedSince

    var value: Bool {
        ConnectionIndicators(connection, hasSavedData: true, savedSince: savedSince).showsSavedData
    }
}

private struct SavedContentLook: ViewModifier {
    private let saved = ShowsSavedData()
    let fades: Bool

    func body(content: Content) -> some View {
        content
            .saturation(saved.value ? 0 : 1)
            .opacity(saved.value && fades ? 0.85 : 1)
            .animation(.smooth, value: saved.value)
    }
}

private struct SavedSurfaceLook: ViewModifier {
    private let saved = ShowsSavedData()

    func body(content: Content) -> some View {
        content
            .saturation(saved.value ? 0 : 1)
            .brightness(saved.value ? -0.07 : 0)
            .animation(.smooth, value: saved.value)
    }
}

private struct SavedButtonTint: ViewModifier {
    private let saved = ShowsSavedData()
    let tint: Color

    func body(content: Content) -> some View {
        content.tint(saved.value ? tint.mix(with: Color(white: 0.4), by: 0.75) : tint)
    }
}

extension View {
    /// What a card the Mac has not confirmed says loses its colour and fades. `fades` is false over a
    /// muted surface, where faded text would be hard to read.
    func mutedWhileSaved(fades: Bool = true) -> some View { modifier(SavedContentLook(fades: fades)) }

    /// A card's own surface turns grey and darker, never see-through: it hides the cards behind it.
    func mutedSurfaceWhileSaved() -> some View { modifier(SavedSurfaceLook()) }

    /// A filled button turns greyish but never looks disabled: it works as always, and the Mac
    /// decides whether a card answered meanwhile was still waiting. Its tint changes, not its
    /// opacity or saturation, which Liquid Glass cannot be drawn through.
    func mutedTintWhileSaved(_ tint: Color) -> some View { modifier(SavedButtonTint(tint: tint)) }
}
