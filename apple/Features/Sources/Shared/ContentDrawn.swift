// implements: phone-connection/measurements
import AlondraContract
import SwiftUI

public extension View {
    /// Calls `action` after the first frame with this screen's content, each time the screen appears
    /// with it or gets another, such as what the Mac sent over what was saved.
    func onContentDrawn(_ document: ViewDocument?, perform action: @escaping @MainActor () -> Void) -> some View {
        let content = document.map(DrawnContent.init)
        return onAppear { if content != nil { FrameCommit.after(action) } }
            .onChange(of: content) { _, content in if content != nil { FrameCommit.after(action) } }
    }
}

private struct DrawnContent: Equatable {
    let key: String, version: String, dataEpoch: String, savedAt: Date?

    init(_ document: ViewDocument) {
        key = document.key; version = document.version; dataEpoch = document.dataEpoch; savedAt = document.savedAt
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
