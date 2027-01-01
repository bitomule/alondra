// implements: phone-connection/saved-data
import CoreGraphics
import Foundation
import XCTest

/// A screen as it was drawn, asked about in points from its top left corner.
struct DrawnPicture {
    private let width: Int
    private let height: Int
    private let scale: CGFloat
    private let bytes: [UInt8]

    init(_ image: CGImage, pixelsPerPoint: CGFloat = 1) throws {
        width = image.width
        height = image.height
        scale = pixelsPerPoint
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        var drawn = [UInt8](repeating: 0, count: image.width * image.height * 4)
        try drawn.withUnsafeMutableBytes { buffer in
            let context = try XCTUnwrap(CGContext(
                data: buffer.baseAddress, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: image.width * 4,
                space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        }
        bytes = drawn
    }

    /// How many pixels of that part have a strong colour: greys and tints of grey have none. `chroma`
    /// is how far apart the red, the green and the blue of such a pixel are, of 255.
    func vivid(within area: CGRect? = nil, over chroma: Int = 102) throws -> Int {
        let whole = CGRect(x: 0, y: 0, width: width, height: height)
        let part = area.map { CGRect(x: $0.minX * scale, y: $0.minY * scale, width: $0.width * scale, height: $0.height * scale).integral } ?? whole
        XCTAssertTrue(whole.contains(part), "\(part) leaves the picture, \(whole)")
        let shown = part.intersection(whole)
        guard !shown.isEmpty else { return 0 }
        return (Int(shown.minY)..<Int(shown.maxY)).reduce(0) { count, y in
            count + (Int(shown.minX)..<Int(shown.maxX)).count { x in
                let parts = colour(x, y)
                return (parts.max() ?? 0) - (parts.min() ?? 0) > chroma
            }
        }
    }

    /// Whether the point has that colour, but for what drawing it on another screen changes.
    func shows(_ red: Int, _ green: Int, _ blue: Int, at point: CGPoint) -> Bool {
        let x = Int(point.x * scale), y = Int(point.y * scale)
        guard (0..<width).contains(x), (0..<height).contains(y) else { return false }
        return zip(colour(x, y), [red, green, blue]).allSatisfy { abs($0 - $1) <= 8 }
    }

    private func colour(_ x: Int, _ y: Int) -> [Int] {
        let first = (y * width + x) * 4
        return bytes[first..<first + 3].map(Int.init)
    }
}

/// The captures of `fixtures/views/delivery-captures` are 390 × 844 screens whose own background runs
/// along their four edges, so a tile shows one whole when its corners are where they fit in the tile's
/// height, over the tile's background.
func assertWholeCapture(_ name: String, in picture: DrawnPicture, tile: CGRect, file: StaticString = #filePath, line: UInt = #line) {
    let width = tile.height * 390 / 844
    let dark = name.contains("dark")
    for (y, edge) in [(tile.minY + 4, "top"), (tile.maxY - 4, "bottom")] {
        for (side, words) in [(CGFloat(-1), "left"), (1, "right")] {
            let inside = CGPoint(x: tile.midX + side * (width / 2 - 3), y: y), outside = CGPoint(x: tile.midX + side * (width / 2 + 4), y: y)
            XCTAssertTrue(dark ? picture.shows(0, 0, 0, at: inside) : picture.shows(242, 242, 247, at: inside),
                          "the \(edge) \(words) corner of \(name) is not drawn", file: file, line: line)
            XCTAssertTrue(picture.shows(237, 228, 216, at: outside), "\(name) goes on past its \(edge) \(words) corner", file: file, line: line)
        }
    }
}
