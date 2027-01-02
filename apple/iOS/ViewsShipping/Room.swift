// implements: iphone-duo
import AlondraFeatures
import SwiftUI

/// The room the window has, and where in it the screen folds while it is only partly open.
///
/// It is read from the container of every arrangement and counts what the bars and the keyboard cover:
/// each arrangement has bars of its own, so a room that changed with them would choose another
/// arrangement, and that one the first again, forever.
public struct Room: Equatable {
    public let origin: CGPoint
    public let size: CGSize
    public private(set) var crease: Crease?

    public init(origin: CGPoint, size: CGSize, crease: Crease?) {
        self.origin = origin
        self.size = size
        self.crease = crease
    }

    public init(_ proxy: GeometryProxy) {
        origin = proxy.frame(in: .global).origin
        let covered = proxy.safeAreaInsets
        size = CGSize(width: proxy.size.width + covered.leading + covered.trailing,
                      height: proxy.size.height + covered.top + covered.bottom)
        if #available(iOS 27.1, *) {
            crease = proxy.reservedRegions(kind: .division).first.map { Crease(frame: $0.frame) }
        }
    }
}
