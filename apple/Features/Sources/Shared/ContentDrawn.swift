// implements: phone-connection/measurements
import SwiftUI

public extension View {
    /// Calls `action` after the first frame with this screen's content, each time the screen appears
    /// with it or gets it.
    func onContentDrawn(_ hasContent: Bool, perform action: @escaping @MainActor () -> Void) -> some View {
        onAppear { if hasContent { FrameCommit.after(action) } }
            .onChange(of: hasContent) { _, hasContent in if hasContent { FrameCommit.after(action) } }
    }
}

/// Core Animation hands a frame to the system when the main run loop is about to sleep or exit, from
/// an observer of its own; one that goes last there runs once that frame has left the app.
public enum FrameCommit {
    @MainActor public static func after(in mode: CFRunLoopMode = .commonModes, _ action: @escaping @MainActor () -> Void) {
        let moments: CFRunLoopActivity = [.beforeWaiting, .exit]
        let observer = CFRunLoopObserverCreateWithHandler(nil, moments.rawValue, false, CFIndex.max) { _, _ in
            MainActor.assumeIsolated { action() }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, mode)
        // Added while the loop already goes to sleep, it would wait for whatever wakes it next.
        CFRunLoopWakeUp(CFRunLoopGetMain())
    }
}
