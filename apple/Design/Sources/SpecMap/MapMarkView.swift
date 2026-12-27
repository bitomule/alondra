// implements: spec-map-apps
import AlondraContract
import SwiftUI

/// How a node changed: the daemon's symbol and word, with a colour that only repeats them.
struct MapMarkView: View {
    let mark: MapMark

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 5) {
            Text(mark.symbol).font(.mono(.caption).weight(.bold)).accessibilityHidden(true)
            Text(mark.word).font(.caption.weight(.medium)).fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(SheetStyle.color(mark.change))
    }
}
