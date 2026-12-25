// implements: spec-map-apps
import AlondraContract

/// What a screen reader says of a row of the map: its title, how it changed and its state, in that
/// order. The daemon words every part in the reader's language.
public enum MapSpeech {
    public static func row(_ title: String, mark: MapMark?, state: SheetLine?) -> String {
        [title, mark?.word, state?.text].compactMap(\.self).joined(separator: ", ")
    }
}
