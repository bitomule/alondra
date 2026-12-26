// implements: spec-map-apps
import AlondraContract
import SwiftUI

/// What a node is, over its content: where it is when the path is shown, its title, how it changed
/// and its state.
public struct MapNodeHeader: View {
    let node: MapNode
    let path: [String]

    public init(node: MapNode, path: [String] = []) { self.node = node; self.path = path }

    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if path.count > 1 {
                Text(path.joined(separator: " › ")).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            Text(node.title).font(.display(.title2, weight: .bold)).foregroundStyle(Palette.ink)
                .fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader)
            if let mark = node.mark { MapMarkView(mark: mark) }
            if let state = node.state { MapStateView(state: state) }
            if let note = node.note { Text(note).font(.footnote).foregroundStyle(.secondary) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
