// implements: iphone-duo
import AlondraFeatures
import SwiftUI

/// The room the window has, and where in it the screen folds while it is only partly open.
struct Room: Equatable {
    var origin = CGPoint.zero
    var size = CGSize.zero
    var crease: Crease?

    init() {}

    init(_ proxy: GeometryProxy) {
        origin = proxy.frame(in: .global).origin
        size = proxy.size
        if #available(iOS 27.1, *) {
            crease = proxy.reservedRegions(kind: .division).first.map { Crease(frame: $0.frame) }
        }
    }
}
