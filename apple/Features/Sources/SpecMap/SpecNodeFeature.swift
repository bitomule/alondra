// implements: spec-map-apps
import AlondraContract
import ComposableArchitecture

/// A node of the map as a screen of the iPhone, pushed over the screen that loads the map. That one
/// keeps the map, its requests and the daemon's news; this one shows its node and passes on what the
/// reader does.
@Reducer
public struct SpecNodeFeature: Sendable {
    public init() {}

    @ObservableState
    public struct State: Equatable {
        public let node: String
        public var specs: SpecMapFeature.State
        /// The one the reader sees: what is asked shows over it.
        public internal(set) var isOnTop = false
        public init(node: String, specs: SpecMapFeature.State) { self.node = node; self.specs = specs }
    }

    public enum Action {
        case specs(SpecMapFeature.Action)
    }

    public var body: some ReducerOf<Self> { EmptyReducer() }
}
