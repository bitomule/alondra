// implements: account-usage
import AlondraContract
import AlondraFeatures
import SwiftUI

/// The usage readout opened: one row per account with its own margin and where it comes from.
public struct MacGaugeParts: View {
    let gauge: AlondraContract.Gauge
    let parts: [GaugePart]
    public init(gauge: AlondraContract.Gauge, parts: [GaugePart]) { self.gauge = gauge; self.parts = parts }
    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline) {
                Text(gauge.label).font(.headline)
                Spacer(minLength: 16)
                Text(gauge.text).font(.headline).monospacedDigit().foregroundStyle(gauge.level == .hot ? .red : .primary)
            }
            ForEach(Array(parts.enumerated()), id: \.offset) { _, part in
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 8) {
                        Text(part.label).fontWeight(.medium)
                        Spacer(minLength: 16)
                        MacGaugeBar(width: 36, value: part.unmeasured == true ? nil : part.value, level: part.level)
                        Text(part.text).monospacedDigit().foregroundStyle(part.level == .hot ? .red : .secondary)
                    }
                    if let detail = part.detail {
                        Text(detail).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }
                .accessibilityElement(children: .combine)
            }
            if let detail = gauge.detail {
                Divider()
                Text(detail).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(16)
        .frame(width: 340, alignment: .leading)
    }
}

/// The bar of a reading in its level's colour; with no figure, only the grey track.
struct MacGaugeBar: View {
    let width: CGFloat
    let value: Double?
    let level: Level

    var body: some View {
        Capsule().fill(.quaternary).frame(width: width, height: 4).overlay(alignment: .leading) {
            if let value {
                Capsule().fill(color).frame(width: width * max(0.06, min(value, 1)))
            }
        }
    }

    private var color: Color {
        switch level { case .calm: .accentColor; case .warm: .orange; case .hot: .red }
    }
}
