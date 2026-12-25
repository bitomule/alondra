// implements: spec-map-apps
import SwiftUI

/// What heads a block of a node.
public struct MapHeading: View {
    let text: String
    public init(_ text: String) { self.text = text }

    public var body: some View {
        Text(text).font(.footnote.weight(.bold)).foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader)
    }
}
