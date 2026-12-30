// implements: spec-map-apps
import SwiftUI

/// What a diagram says as lines, one per box and per arrow. The daemon indents a line two spaces per
/// level and starts the ones that hang from another with «└».
struct MermaidListView: View {
    let lines: [String]
    @ScaledMetric(relativeTo: .subheadline) private var indent: CGFloat = 16

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(lines.indices, id: \.self) { index in
                let line = MermaidListLine(lines[index])
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    if line.hangs { Text(verbatim: "└").foregroundStyle(Palette.slate) }
                    Text(verbatim: line.text).fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(verbatim: line.text))
                .padding(.leading, CGFloat(line.depth) * indent)
            }
        }
        .font(.subheadline)
        .foregroundStyle(Palette.ink)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct MermaidListLine {
    let depth: Int
    let hangs: Bool
    let text: String

    init(_ line: String) {
        let unindented = line.drop { $0 == " " }
        depth = (line.count - unindented.count) / 2
        hangs = unindented.hasPrefix("└ ")
        text = String(hangs ? unindented.dropFirst(2) : unindented)
    }
}
