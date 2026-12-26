// implements: spec-map-apps
import SwiftUI

extension View {
    /// A navigation title inside a Mac sheet renames the window behind it, also once the sheet is gone.
    @ViewBuilder func specSheetTitle(_ title: Text) -> some View {
        #if os(macOS)
        safeAreaInset(edge: .top, spacing: 0) {
            VStack(spacing: 0) {
                title.font(.headline).accessibilityAddTraits(.isHeader)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 20).padding(.vertical, 14)
                Divider()
            }
            .background(.background)
        }
        #else
        navigationTitle(title).navigationBarTitleDisplayMode(.inline)
        #endif
    }
}
