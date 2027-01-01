// implements: iphone-duo
import SwiftUI

public extension View {
    /// The title of a screen: in the navigation bar, or over its own content beside a list, where the
    /// bar is shared and a title in it would sit over the list or on the fold.
    func paneTitle(_ title: Text) -> some View { modifier(PaneTitle(title: title)) }
}

private struct PaneTitle: ViewModifier {
    let title: Text
    @Environment(\.sharesBackground) private var besideList

    func body(content: Content) -> some View {
        if besideList {
            content.safeAreaInset(edge: .top, spacing: 0) {
                title.font(.display(.title3, weight: .bold)).foregroundStyle(Palette.ink).lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20).padding(.vertical, 8)
                    .accessibilityAddTraits(.isHeader)
            }
        } else {
            content.navigationTitle(title)
        }
    }
}
