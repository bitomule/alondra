// implements: phone-connection/ahead
import AlondraContract
import AlondraFeed
import SwiftUI

/// Tells the Mac session which rows each list has on screen, so it asks for their screens in advance.
public struct ScreensAhead: Sendable {
    let show: @Sendable ([ScreenInSight], String) async -> Void

    public init(show: @escaping @Sendable ([ScreenInSight], String) async -> Void) { self.show = show }
}

public extension EnvironmentValues {
    /// Nil where nothing is asked for in advance, such as the Mac.
    @Entry var screensAhead: ScreensAhead?
}

public extension View {
    /// This row leads to `screen`: while it is in sight, the list it is in asks for it in advance.
    func leads(to screen: ScreenInSight?) -> some View { modifier(LeadsToScreen(screen: screen)) }

    /// A row of a card of the queue, which may not have its content yet.
    func leads(toCard id: String, showing card: AlondraContract.Card?) -> some View {
        leads(to: ScreenInSight(key: .card(id), mark: card?.aheadMark ?? ""))
    }

    /// Asks in advance for the screens the rows in sight of this list lead to.
    func asksAhead(as list: String) -> some View { modifier(AsksAhead(list: list)) }
}

public extension TasksBoard.Line {
    /// What the task does at each moment is left out: it changes all the time, and the task itself
    /// is brought up to date when it opens.
    var screenAhead: ScreenInSight? {
        ScreenInSight(link, mark: ([title, state ?? "", icon.rawValue, "\(waiting)"] + marks).joined(separator: "\n"))
    }
}

public extension AlondraContract.Card {
    var screenAhead: ScreenInSight? { ScreenInSight(link, mark: aheadMark) }
    fileprivate var aheadMark: String { [title, meta ?? ""].joined(separator: "\n") }
}

public extension TaskDetail {
    var specsAhead: ScreenInSight? {
        ScreenInSight(specsLink?.link, mark: specs.elements.map { "\($0)" }.joined(separator: "\n"))
    }
}

private struct RowsInSight: PreferenceKey {
    static var defaultValue: [ScreenInSight] { [] }
    static func reduce(value: inout [ScreenInSight], nextValue: () -> [ScreenInSight]) { value += nextValue() }
}

private struct LeadsToScreen: ViewModifier {
    let screen: ScreenInSight?
    @State private var visible = false

    func body(content: Content) -> some View {
        content
            .onScrollVisibilityChange(threshold: 0.2) { visible = $0 }
            .preference(key: RowsInSight.self, value: visible ? [screen].compactMap(\.self) : [])
    }
}

private struct AsksAhead: ViewModifier {
    let list: String
    @Environment(\.screensAhead) private var ahead
    @State private var rows: [ScreenInSight] = []

    func body(content: Content) -> some View {
        content
            .onPreferenceChange(RowsInSight.self) { [$rows] in $rows.wrappedValue = $0 }
            .task(id: rows) { await ahead?.show(rows, list) }
            .onDisappear { [ahead, list] in Task { await ahead?.show([], list) } }
    }
}
