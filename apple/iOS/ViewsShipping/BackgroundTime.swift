// implements: phone-connection
import Synchronization
import UIKit

/// Keeps the app awake in the background until `end()`, or until iOS says the time is over.
final class BackgroundTime: Sendable {
    private enum State {
        case starting, held(UIBackgroundTaskIdentifier), over
    }

    private let application: UIApplication
    private let state = Mutex(State.starting)

    init(name: String, in application: UIApplication) {
        self.application = application
        let task = application.beginBackgroundTask(withName: name) { self.end() }
        let over = state.withLock { state in
            if case .over = state { return true }
            state = .held(task)
            return false
        }
        if over { application.endBackgroundTask(task) }
    }

    func end() {
        let held: UIBackgroundTaskIdentifier? = state.withLock { state in
            defer { state = .over }
            if case let .held(task) = state { return task }
            return nil
        }
        if let held, held != .invalid { application.endBackgroundTask(held) }
    }
}
