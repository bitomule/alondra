import SwiftUI

/// What stands in the place of an image on the web while it loads, once it came and when its
/// server did not give it.
public struct WebImagePhase: View {
    private let phase: AsyncImagePhase
    private let url: URL
    private let label: String

    public init(phase: AsyncImagePhase, url: URL, label: String) {
        self.phase = phase
        self.url = url
        self.label = label
    }

    // implements: node-content/apps/an-image-that-could-not-be-loaded-says-why
    public var body: some View {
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
}
