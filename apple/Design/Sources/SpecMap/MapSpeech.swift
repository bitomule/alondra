// implements: spec-map-apps
import AlondraContract

/// What a screen reader says of a row of the map: its title, how it changed, its state and its
/// note, in that order. The daemon words every part in the reader's language.
public enum MapSpeech {
    public static func row(_ title: String, mark: MapMark?, state: SheetLine?, note: String? = nil) -> String {
        [title, mark?.word, state?.text, note].compactMap(\.self).joined(separator: ", ")
    }
}
