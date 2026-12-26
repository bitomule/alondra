// implements: spec-map-apps
import AlondraContract
import SwiftUI

/// The state of a node in a delivery: the icon and the word the daemon gave it.
struct MapStateView: View {
    let state: SheetLine

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 5) {
            Image(systemName: SheetStyle.symbol(state.icon, state.tone)).accessibilityHidden(true)
            Text(state.text).fixedSize(horizontal: false, vertical: true)
        }
        .font(.caption.weight(.semibold))
        .foregroundStyle(SheetStyle.color(state.tone))
    }
}
