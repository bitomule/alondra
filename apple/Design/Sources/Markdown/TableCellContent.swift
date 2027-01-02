// implements: node-content/apps/an-image-in-a-table-is-drawn-in-its-cell
import SwiftUI

/// The text of a table cell and its images, one below the other.
public struct TableCellContent: View {
    /// Two columns of images fit side by side on an iPhone; each then grows into the room its column has.
    static let imageWidth: CGFloat = 120
    private static let widestImage: CGFloat = 260

    public let cell: AttributedString
    public let alignment: MarkdownBlock.ColumnAlignment

    public init(_ cell: AttributedString, alignment: MarkdownBlock.ColumnAlignment = .leading) {
        self.cell = cell
        self.alignment = alignment
    }

    public var body: some View {
        if TableCellPart.holdsImage(cell) {
            VStack(alignment: horizontalAlignment, spacing: 8) {
                ForEach(TableCellPart.parts(of: cell).enumerated(), id: \.offset) { _, part in
                    switch part {
                    case .text(let text):
                        Text(text)
                    case .image(let url, let alt):
                        MarkdownImage(url: url, alt: alt, alignment: horizontalAlignment)
                            .frame(idealWidth: Self.imageWidth, maxWidth: Self.widestImage)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        } else {
            Text(cell)
        }
    }

    private var horizontalAlignment: HorizontalAlignment {
        switch alignment {
        case .leading: .leading
        case .center: .center
        case .trailing: .trailing
        }
    }
}
