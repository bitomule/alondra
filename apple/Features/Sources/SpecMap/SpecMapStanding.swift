// implements: spec-map-apps
import AlondraContract
import AlondraDesign
import SwiftUI

/// Where the specs of the map stand and what they change, as the daemon wrote both.
struct SpecMapStanding: View {
    let map: SpecMap

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(map.stage).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            Text(map.summary).font(.subheadline).foregroundStyle(Palette.ink)
        }
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityElement(children: .combine)
    }
}
