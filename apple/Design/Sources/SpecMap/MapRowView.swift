// implements: spec-map-apps
import AlondraContract
import SwiftUI

/// A node of the map in one row: its title, how it changed, its state in a delivery and whether a
/// change waits to be sent on it.
public struct MapRowView: View {
    let title: String
    let detail: String?
    let mark: MapMark?
    let state: SheetLine?
    let hasRequest: Bool

    public init(title: String, detail: String? = nil, mark: MapMark? = nil, state: SheetLine? = nil, hasRequest: Bool = false) {
        self.title = title; self.detail = detail; self.mark = mark; self.state = state; self.hasRequest = hasRequest
    }

    public init(node: MapNode, hasRequest: Bool = false) {
        self.init(title: node.title, detail: node.note, mark: node.mark, state: node.state, hasRequest: hasRequest)
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink)
                .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
            if let detail { Text(detail).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
            if let mark { MapMarkView(mark: mark) }
            if let state { MapStateView(state: state) }
            if hasRequest {
                Label { Text("Change requested", tableName: "AlondraDesign", bundle: #bundle) } icon: { Image(systemName: "text.bubble.fill") }
                    .font(.caption.weight(.semibold)).foregroundStyle(Palette.dawn)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: MapSpeech.row(title, mark: mark, state: state, note: detail)))
        .accessibilityValue(hasRequest ? Text("Change requested", tableName: "AlondraDesign", bundle: #bundle) : Text(verbatim: ""))
    }
}
