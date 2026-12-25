// implements: program-updates
import AlondraContract
import AlondraDesign
import SwiftUI

/// The "Settings" row that says there is a program to update, with the daemon's line under it.
public struct ProgramsSettingsLine: View {
    let line: Notice
    let open: () -> Void

    public init(line: Notice, open: @escaping () -> Void) { self.line = line; self.open = open }

    public var body: some View {
        Button(action: open) {
            HStack(spacing: 10) {
                Image(systemName: "gearshape")
                VStack(alignment: .leading, spacing: 2) {
                    Text("Settings").foregroundStyle(Palette.ink)
                    Text(verbatim: line.text).font(.footnote).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("programs.settingsLine")
    }
}
