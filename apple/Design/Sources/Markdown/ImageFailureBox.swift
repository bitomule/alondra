import SwiftUI

public enum ImageFailure: Equatable, Sendable {
    /// A copy Alondra stores that the Mac did not give.
    case stored(CardAttachmentFiles.Failure)
    /// An image its web server did not give.
    case web(host: String)
    /// A file that came and holds no image this device can draw.
    case unreadable
}

/// Stands in the place of an image that could not be loaded, with its name and why.
public struct ImageFailureBox: View {
    private let label: String
    private let failure: ImageFailure
    private let retry: () -> Void

    public init(label: String, failure: ImageFailure, retry: @escaping () -> Void = {}) {
        self.label = label
        self.failure = failure
        self.retry = retry
    }

    // implements: node-content/apps/an-image-that-could-not-be-loaded-says-why
    public var body: some View {
        if failure == .stored(.unreachable) {
            Button(action: retry) { box }
                .buttonStyle(.plain)
        } else {
            box.accessibilityElement(children: .combine)
        }
    }

    private var box: some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(label)
                reason.font(.caption)
            }
        } icon: {
            Image(systemName: "photo")
        }
        .font(.callout)
        .foregroundStyle(.secondary)
        .padding(10)
        .background(Palette.night.opacity(0.5), in: .rect(cornerRadius: 10))
        .contentShape(.rect)
    }

    @ViewBuilder private var reason: some View {
        switch failure {
        case .stored(let failure):
            AttachmentFailureText(failure: failure)
        case .web(let host):
            Text("Couldn’t load it from \(host)", tableName: "AlondraDesign", bundle: #bundle)
        case .unreadable:
            Text("This image can’t be shown here", tableName: "AlondraDesign", bundle: #bundle)
        }
    }
}

extension View {
    func describedAsImage(_ label: String) -> some View {
        accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(label))
            .accessibilityAddTraits(.isImage)
    }
}
