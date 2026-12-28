// implements: phone-connection
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// The PR's buttons: request changes, then the main action (merge, or hand the
/// conflicts back). Opening the PR on its host lives in the toolbar.
struct PRActionBar: View {
    let store: StoreOf<PRReviewFeature>
    let review: PRReview

    var body: some View {
        GlassActionBar {
            if let changes = review.requestChanges {
                if changes.enabled {
                    Button { store.send(.perform(changes)) } label: {
                        GlassBarLabel(changes.label)
                    }
                    .buttonStyle(.glass)
                } else {
                    held(changes, systemImage: "text.bubble")
                }
            }
            if let conflicts = review.resolveConflicts {
                if conflicts.enabled {
                    Button { store.send(.perform(conflicts)) } label: {
                        GlassBarLabel(conflicts.label, systemImage: "arrow.triangle.branch")
                    }
                    .buttonStyle(.glassProminent).mutedTintWhileSaved(Palette.dawn)
                } else {
                    held(conflicts, systemImage: "arrow.triangle.branch")
                }
            } else if let merge = review.merge {
                if merge.enabled { mergeButton(merge) } else { held(merge, systemImage: "square.stack.3d.up") }
            }
        }
    }

    /// An action the server holds back: its reason, on the bar's glass, in place of the button;
    /// never a grey button that does nothing. Without a reason there is nothing to show.
    @ViewBuilder private func held(_ action: WireAction, systemImage: String) -> some View {
        if let reason = action.disabledReason {
            GlassBarLabel(reason, systemImage: systemImage)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 16).padding(.vertical, 12)
                .foregroundStyle(.secondary)
                .glassEffect(.regular, in: .capsule)
                .accessibilityElement(children: .combine)
        }
    }

    /// The server picks how to merge and sends it on the button; it offers a menu only when
    /// pressing has to choose something else first, such as changes not sent yet.
    @ViewBuilder private func mergeButton(_ merge: WireAction) -> some View {
        VStack(spacing: 6) {
            if merge.presentation == .menu, !merge.options.isEmpty {
                Menu {
                    ForEach(merge.options, id: \.id) { option in
                        Button(option.label) { store.send(.perform(merge, optionID: option.id)) }
                    }
                } label: {
                    GlassBarLabel("\(merge.label)…", systemImage: "arrow.triangle.merge")
                }
                .menuStyle(.button).buttonStyle(.glassProminent)
                .mutedTintWhileSaved(Palette.sageDeep)
            } else {
                Button { store.send(.perform(merge)) } label: {
                    GlassBarLabel(merge.label, systemImage: "arrow.triangle.merge")
                }
                .buttonStyle(.glassProminent).mutedTintWhileSaved(Palette.sageDeep)
            }
            if let description = merge.description {
                Text(MarkdownBlock.inline(description))
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 16).padding(.vertical, 8)
                    .glassEffect(.regular, in: .rect(cornerRadius: 16))
            }
        }
    }
}
