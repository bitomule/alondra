import SwiftUI

/// An image a document shows on its own line. The copies Alondra stores and `https` images on
/// GitHub load by themselves; another `https` image waits for the user to load it, since its
/// server learns who opened the card and when. Any other source shows its alt text in its place, and
/// one that fails also says why.
public struct MarkdownImage: View {
    public let url: URL
    public let alt: String
    private let alignment: HorizontalAlignment
    @Environment(\.storedFiles) private var storedFiles
    @State private var loadAsked = false

    // implements: node-content/apps/images
    public nonisolated static func loadsByItself(_ url: URL) -> Bool {
        guard MarkdownParser.isWeb(url), let host = url.host()?.lowercased() else { return false }
        return host == "github.com" || host.hasSuffix(".githubusercontent.com")
    }

    /// What the box of an image that waits for the user says; `nil` when nothing waits.
    public nonisolated static func textToLoad(_ url: URL) -> String? {
        guard MarkdownParser.isWeb(url), !loadsByItself(url) else { return nil }
        return String(localized: "Load from \(url.host() ?? "")", table: "AlondraDesign", bundle: #bundle)
    }

    public init(url: URL, alt: String, alignment: HorizontalAlignment = .leading) {
        self.url = url
        self.alt = alt
        self.alignment = alignment
    }

    private var label: String {
        guard alt.isEmpty else { return alt }
        return StoredImage.attachment(url) == nil ? url.lastPathComponent : String(localized: "Image", table: "AlondraDesign", bundle: #bundle)
    }

    public var body: some View {
        Group {
            if !loadAsked, let loadText = Self.textToLoad(url) {
                Button { loadAsked = true } label: { waiting(loadText) }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text(label))
                    .accessibilityHint(Text(loadText))
            } else {
                image
            }
        }
        .frame(maxWidth: 560, maxHeight: 280, alignment: Alignment(horizontal: alignment, vertical: .center))
    }

    private func waiting(_ loadText: String) -> some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(label)
                Text(loadText)
                    .font(.caption)
                    .foregroundStyle(Palette.dawn)
            }
        } icon: {
            Image(systemName: "photo.badge.arrow.down")
        }
        .font(.callout)
        .foregroundStyle(.secondary)
        .padding(10)
        .background(Palette.night.opacity(0.5), in: .rect(cornerRadius: 10))
        .contentShape(.rect)
    }

    @ViewBuilder private var image: some View {
        if MarkdownParser.isWeb(url) {
            AsyncImage(url: url) { phase in
                switch phase {
                case .success(let image):
                    ViewThatFits(in: [.horizontal, .vertical]) {
                        image
                        image.resizable().scaledToFit()
                    }
                    .describedAsImage(label)
                case .failure:
                    ImageFailureBox(label: label, failure: .web(host: url.host() ?? ""))
                default:
                    ProgressView()
                        .frame(maxWidth: .infinity, minHeight: 60)
                        .describedAsImage(label)
                }
            }
        } else if let attachment = StoredImage.attachment(url) {
            if let storedFiles {
                StoredImageView(attachment: attachment, files: storedFiles, label: label, alignment: alignment)
            } else {
                placeholder(local: false)
            }
        } else {
            placeholder(local: url.scheme == nil)
        }
    }

    private func placeholder(local: Bool) -> some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(label)
                if local {
                    Text("Local image, not available here", tableName: "AlondraDesign", bundle: #bundle)
                        .font(.caption)
                }
            }
        } icon: {
            Image(systemName: "photo")
        }
        .font(.callout)
        .foregroundStyle(.secondary)
        .padding(10)
        .background(Palette.night.opacity(0.5), in: .rect(cornerRadius: 10))
        .describedAsImage(label)
    }
}
