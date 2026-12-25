// implements: card-reading
import AlondraContract
import AlondraDesign
import AppKit
import SwiftUI
import Testing

@MainActor
@Suite struct CardFamilyColourTests {
    @Test func eachFamilyHasItsColour() {
        #expect(Kind(.problem).tint == Palette.rose)
        #expect(Kind(.authorize).tint == Palette.plum)
        #expect(Kind(.know).tint == Palette.sage)
        #expect(Kind(.decide).tint == Palette.dawn)
    }

    @Test(arguments: [NSAppearance.Name.aqua, .darkAqua], [CardKind.problem, .authorize, .know])
    func aFamilyColourReadsOnTheCard(_ appearance: NSAppearance.Name, _ kind: CardKind) throws {
        #expect(try contrast(Kind(kind).tint, Palette.card, appearance) >= 4.5)
    }

    private func contrast(_ text: Color, _ background: Color, _ appearance: NSAppearance.Name) throws -> Double {
        var luminances: [Double] = []
        try #require(NSAppearance(named: appearance)).performAsCurrentDrawingAppearance {
            luminances = [text, background].compactMap { NSColor($0).usingColorSpace(.sRGB) }.map { colour in
                let channels = [colour.redComponent, colour.greenComponent, colour.blueComponent].map { value in
                    value <= 0.04045 ? Double(value) / 12.92 : pow((Double(value) + 0.055) / 1.055, 2.4)
                }
                return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2]
            }
        }
        try #require(luminances.count == 2)
        return (luminances.max()! + 0.05) / (luminances.min()! + 0.05)
    }
}
