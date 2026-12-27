// implements: spec-map-apps
import AlondraContract
import SwiftUI

/// Facts of a node, each under its name; one that is a node opens it.
struct MapFactsView: View {
    let facts: [MapFact]
    let open: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(facts.indices, id: \.self) { index in
                let fact = facts[index]
                if let node = fact.node {
                    Button { open(node) } label: { content(fact, leadsOn: true).contentShape(.rect) }.buttonStyle(.plain)
                } else {
                    content(fact).textSelection(.enabled)
                }
            }
        }
    }

    private func content(_ fact: MapFact, leadsOn: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(fact.label).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            Text(fact.value).font(.subheadline).foregroundStyle(leadsOn ? Palette.dawn : Palette.ink)
                .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
            if let mark = fact.mark { MapMarkView(mark: mark) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}
