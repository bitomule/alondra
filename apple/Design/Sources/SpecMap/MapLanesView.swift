// implements: spec-map-apps
import AlondraContract
import SwiftUI

/// The steps of a scenario by lanes. A lane that changed is read as what it said before and what it
/// says now; the others show their steps once, and no single step carries a mark.
struct MapLanesView: View {
    let lanes: [MapLane]

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            ForEach(lanes.indices, id: \.self) { index in
                let lane = lanes[index]
                SheetLaneRow(label: lane.label, kind: lane.kind) {
                    if let before = lane.before {
                        side(before.label, before.steps, fades: true)
                        side(before.now, lane.steps)
                    } else {
                        steps(lane.steps)
                    }
                }
            }
        }
    }

    private func side(_ label: String, _ content: [MapStep], fades: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label).font(.caption.weight(.bold)).foregroundStyle(.secondary)
            steps(content).opacity(fades ? 0.7 : 1)
        }
        .accessibilityElement(children: .combine)
    }

    private func steps(_ steps: [MapStep]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(steps.indices, id: \.self) { SheetStepView(step: SheetStep(text: steps[$0].text, table: steps[$0].table)) }
        }
    }
}
