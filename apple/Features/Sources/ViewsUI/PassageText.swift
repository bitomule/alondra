// implements: spec-map-apps
import AlondraDesign
import SwiftUI

/// What is written on a passage of a card's text.
public enum PassagePurpose: Sendable {
    /// A comment the app keeps until a button of the card sends it.
    case comment
    /// A change asked of the agent, which Alondra keeps.
    case change

    func hint(written: Bool) -> String {
        switch (self, written) {
        case (.comment, false): String(localized: "Add comment")
        case (.comment, true): String(localized: "Edit comment")
        case (.change, false): String(localized: "Request a change")
        case (.change, true): String(localized: "Edit the request")
        }
    }
}

/// A card's text whose passages can be chosen to write about them.
public struct PassageText: View {
    private static let spacing: CGFloat = 6

    let segments: [MarkdownSegment]
    let tint: Color
    let purpose: PassagePurpose
    let written: (MarkdownBlock) -> String?
    let onTap: (MarkdownBlock) -> Void

    public init(blocks: [MarkdownBlock], tint: Color, purpose: PassagePurpose, written: @escaping (MarkdownBlock) -> String?, onTap: @escaping (MarkdownBlock) -> Void) {
        segments = MarkdownParser.segments(blocks); self.tint = tint; self.purpose = purpose; self.written = written; self.onTap = onTap
    }

    /// SwiftUI compares what each row's closure holds, so none holds the whole text: comparing it
    /// once per row stopped the app for half a minute with a thousand paragraphs.
    public var body: some View {
        LazyVStack(alignment: .leading, spacing: Self.spacing) {
            ForEach(segments) { segment in
                switch segment {
                case .block(let block):
                    BlockRow(block: block, comment: written(block), tint: tint, purpose: purpose) { [onTap] in onTap(block) }
                        .joinedToNextPiece(block, spacing: Self.spacing)
                case .table(let rows):
                    TableRows(rows: rows, comments: Dictionary(rows.compactMap { row in written(row).map { (row.anchor, $0) } }, uniquingKeysWith: { first, _ in first }),
                              tint: tint, purpose: purpose, onTap: onTap)
                }
            }
        }
    }
}
