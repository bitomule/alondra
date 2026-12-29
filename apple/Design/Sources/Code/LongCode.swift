// implements: card-reading/huge-content
import Foundation

/// What a card shows of a block of code. A long one shows its start, and opens whole in its reader.
public struct LongCode: Hashable, Sendable {
    public static let wholeLines = 100
    public static let previewLines = 30
    public static let lineCharacters = 1_000

    /// The start of the code, or nil when the card shows it whole.
    public let preview: String?
    public let lineCount: Int

    public init(_ code: String) {
        var lines = 0
        var length = 0
        var longest = 0
        for byte in code.utf8 {
            if byte == UInt8(ascii: "\n") {
                lines += 1
                longest = max(longest, length)
                length = 0
            } else {
                length += 1
            }
        }
        lines += 1
        longest = max(longest, length)
        lineCount = lines

        let folds = lines > Self.wholeLines
            || (longest > Self.lineCharacters && Self.split(code).contains { Self.isLong($0) })
        guard folds else { preview = nil; return }
        preview = Self.split(code, maxSplits: Self.previewLines).prefix(Self.previewLines).map { line in
            Self.isLong(line) ? line.prefix(Self.lineCharacters) + "…" : String(line)
        }.joined(separator: "\n")
    }

    private static func split(_ code: String, maxSplits: Int = .max) -> [Substring] {
        code.split(maxSplits: maxSplits, omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" }
    }

    static func isLong(_ line: Substring) -> Bool {
        line.utf8.count > lineCharacters && !line.dropFirst(lineCharacters).isEmpty
    }
}
