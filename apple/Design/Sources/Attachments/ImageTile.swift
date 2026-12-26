// implements: delivery-card/captures
import AlondraContract
import SwiftUI

/// A card's image drawn whole in the card with its file name below: it downloads as soon as it shows,
/// and a tap opens it full screen.
struct ImageTile: View {
    let attachment: Attachment
    let files: CardAttachmentFiles
    let height: CGFloat
    let open: (URL) -> Void
    @State private var thumbnail: CGImage?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            tile
            Text(attachment.name).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
        }
    }

    private var tile: some View {
        let phase = files.phase(attachment)
        return ZStack {
            Palette.dusk
            switch phase {
            case .ready(let file):
                if let thumbnail {
                    Button { open(file) } label: {
                        Image(decorative: thumbnail, scale: 1).resizable().scaledToFit()
                            .frame(maxWidth: .infinity, minHeight: height, maxHeight: height)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text("Image, \(attachment.name), \(attachment.sizeText)"))
                    .accessibilityHint(Text("Opens it full screen"))
                    .accessibilityIdentifier("cardAttachment.image.\(attachment.id)")
                } else {
                    ProgressView()
                }
            case .idle, .loading:
                ProgressView().accessibilityLabel(Text("Downloading \(attachment.name)"))
            case .failed(let failure):
                VStack(spacing: 8) {
                    Image(systemName: "photo").font(.title2).foregroundStyle(.secondary)
                    AttachmentFailureNote(failure: failure) { files.load(attachment) }
                        .font(.caption).foregroundStyle(Palette.rose).multilineTextAlignment(.center)
                }
                .padding(12)
            }
        }
        .frame(maxWidth: .infinity, minHeight: height, maxHeight: height)
        .clipShape(.rect(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Palette.hairline))
        .onAppear { files.load(attachment) }
        .task(id: phase) {
            guard case .ready(let file) = phase, thumbnail == nil else { return }
            thumbnail = await AttachmentPreviewImage.image(at: file, maxPixels: 1200)
        }
    }
}
