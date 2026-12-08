import AlondraMermaid
import SnapshotTesting
import SwiftUI
import UIKit
import XCTest

/// Every corpus diagram at the width of an iPhone 17 Pro, and a large flowchart at the width of a
/// Mac window.
@MainActor
final class MermaidSnapshotTests: XCTestCase {
    private static let iPhoneWidth: CGFloat = 393
    private static let macWidth: CGFloat = 1000

    private static var fixtures: URL {
        get throws {
            URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["TEST_SRCDIR"]))
                .appendingPathComponent("_main/apple/Mermaid/Fixtures/valid")
        }
    }

    private static func corpus() throws -> [String] {
        try FileManager.default.contentsOfDirectory(atPath: fixtures.path)
            .filter { $0.hasSuffix(".mmd") }
            .map { String($0.dropLast(4)) }
            .sorted()
    }

    private static func diagram(_ name: String) throws -> Diagram {
        try Mermaid.parse(String(contentsOf: fixtures.appendingPathComponent("\(name).mmd"), encoding: .utf8))
    }

    func test_corpus() throws {
        let names = try Self.corpus()
        XCTAssertGreaterThanOrEqual(names.count, 40)
        for name in names {
            let layout = Mermaid.layout(try Self.diagram(name), typography: MermaidTypography(size: 14))
            assertAppSnapshot(
                of: Self.frame(layout, theme: .sample(size: 14), width: Self.iPhoneWidth),
                as: Self.image, named: "light", testName: "test_corpus_\(name)"
            )
        }
    }

    func test_largeFlowchartAtMacWidth() throws {
        let layout = Mermaid.layout(try Self.diagram("flow_thirty_nodes"), typography: MermaidTypography(size: 13))
        assertAppSnapshot(
            of: Self.frame(layout, theme: .sample(size: 13), width: Self.macWidth),
            as: Self.image, named: "light"
        )
    }

    /// The diagram at its natural size, scaled down only when wider than the screen.
    private static func frame(_ layout: MermaidLayout, theme: MermaidTheme, width: CGFloat) -> AnyView {
        let available = width - 32
        let scale = min(1, available / max(layout.size.width, 1))
        return AnyView(
            MermaidCanvas(layout: layout, theme: theme)
                .scaleEffect(scale, anchor: .topLeading)
                .frame(width: layout.size.width * scale, height: layout.size.height * scale, alignment: .topLeading)
                .padding(16)
                .frame(width: width, alignment: .leading)
                .background(theme.background)
        )
    }

    private static var image: Snapshotting<AnyView, UIImage> {
        let base = Snapshotting<AnyView, UIImage>.image(
            perceptualPrecision: 0.98, layout: .sizeThatFits, traits: .init(userInterfaceStyle: .light)
        )
        return Snapshotting(pathExtension: base.pathExtension, diffing: base.diffing) { value in
            base.snapshot(value).map { image in
                image.pngData().flatMap { UIImage(data: $0, scale: image.scale) } ?? image
            }
        }
    }
}

private extension MermaidTheme {
    var background: Color { labelBackground }

    static func sample(size: CGFloat) -> MermaidTheme {
        func color(_ value: UInt32) -> Color {
            Color(red: Double((value >> 16) & 0xFF) / 255, green: Double((value >> 8) & 0xFF) / 255, blue: Double(value & 0xFF) / 255)
        }
        return MermaidTheme(
            typography: MermaidTypography(size: size),
            text: color(0x1F2430),
            mutedText: color(0x5C6370),
            nodeFill: color(0xF4F1EA),
            nodeStroke: color(0x8A8F99),
            edge: color(0x5C6370),
            labelBackground: color(0xFFFFFF),
            clusterFill: color(0xEEF3F8),
            clusterStroke: color(0xB7C3D0),
            noteFill: color(0xFFF4D6),
            noteStroke: color(0xD9B75F),
            accent: color(0xD9774A)
        )
    }
}
