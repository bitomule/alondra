// implements: iphone-duo
import CoreGraphics

/// How the workspace is laid out in the room it has. The room and the crease decide, never the model
/// of the phone: half of an open iPhone Duo beside another app is as narrow as a closed one.
public enum DeskArrangement: Equatable, Sendable {
    /// The tabs, with the stack of cards.
    case stack
    /// The list beside what is open.
    case columns
    /// The list on one side of a crease that runs down the screen and what is open on the other.
    case book
    /// What is read above a crease that runs across the screen, and what is touched below it.
    case laptop

    static let leastWidth: CGFloat = 600
    static let leastHeight: CGFloat = 500

    public static func fitting(_ room: CGSize, crease: Crease?) -> Self {
        guard room.width >= leastWidth, room.height >= leastHeight else { return .stack }
        guard let crease, crease.parts(room) else { return .columns }
        return crease.runsDown ? .book : .laptop
    }
}

/// The band the system keeps clear along the fold while the screen is only partly open.
public struct Crease: Equatable, Sendable {
    public let frame: CGRect

    public init(frame: CGRect) { self.frame = frame }

    public var runsDown: Bool { frame.height > frame.width }

    /// Whether it leaves room on both sides: one along the edge of a window parts nothing.
    func parts(_ room: CGSize) -> Bool {
        runsDown ? frame.minX > 0 && frame.maxX < room.width : frame.minY > 0 && frame.maxY < room.height
    }

    public func pages(in room: CGSize) -> (first: CGRect, second: CGRect) {
        runsDown
            ? (CGRect(x: 0, y: 0, width: frame.minX, height: room.height),
               CGRect(x: frame.maxX, y: 0, width: max(room.width - frame.maxX, 0), height: room.height))
            : (CGRect(x: 0, y: 0, width: room.width, height: frame.minY),
               CGRect(x: 0, y: frame.maxY, width: room.width, height: max(room.height - frame.maxY, 0)))
    }
}
