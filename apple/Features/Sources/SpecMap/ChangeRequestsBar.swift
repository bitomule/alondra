// implements: spec-map-apps
import AlondraDesign
import ComposableArchitecture
import SwiftUI

/// The changes of the whole card that wait to be sent, wherever the reader is in it.
public struct ChangeRequestsBar: View {
    let store: StoreOf<SpecMapFeature>
    public init(store: StoreOf<SpecMapFeature>) { self.store = store }

    public var body: some View {
        let count = store.shownRequests.count
        if count > 0, store.canRequest {
            Button { store.send(.listTapped) } label: {
                HStack(spacing: 8) {
                    Image(systemName: "text.bubble.fill").accessibilityHidden(true)
                    Text("\(count) changes requested · Review and send").multilineTextAlignment(.leading)
                    Spacer(minLength: 4)
                    Image(systemName: "chevron.up").font(.caption.weight(.bold)).accessibilityHidden(true)
                }
                .font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink)
                .padding(.horizontal, 16).padding(.vertical, 8).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .contentShape(.rect(cornerRadius: 22))
            }
            .buttonStyle(.plain)
            .modifier(BarSurface())
            .accessibilityIdentifier("specs.requests")
        }
    }
}

/// On the iPhone the screen scrolls under the bar. On the Mac the bar has a row of its own, so it has nothing to float over.
private struct BarSurface: ViewModifier {
    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: 22, style: .continuous)
        #if os(macOS)
        content.background(Palette.dawn.opacity(0.25), in: shape).overlay(shape.strokeBorder(Palette.hairline))
        #else
        content.glassEffect(.regular.tint(Palette.dawn.opacity(0.25)).interactive(), in: shape)
        #endif
    }
}
