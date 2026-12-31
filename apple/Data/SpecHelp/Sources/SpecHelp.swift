/// What Probata says of the specs of one open project while someone changes them. It checks off the
/// main thread, one version at a time, and answers from the last check that ended, so nobody who
/// writes waits for it.
public actor SpecHelp {
    public enum CheckResult: Equatable, Sendable {
        case checked([SpecProblem])
        /// The check could not be done. What is asked is still answered from the one before.
        case failed(SpecHelpFailure)
    }

    /// The result of each check of the newest version there was when it ended. For one reader.
    public nonisolated let results: AsyncStream<CheckResult>

    typealias Check = @Sendable ([SpecFile], SpecLanguage) async throws(SpecHelpFailure) -> CheckedSpecs

    private struct Version {
        let files: [SpecFile]
        let onScreen: String
    }

    private let language: SpecLanguage
    private let check: Check
    private let deliver: AsyncStream<CheckResult>.Continuation
    private var waiting: Version?
    private var isChecking = false
    private var isClosed = false
    private var latest: CheckedSpecs?
    /// The last check that could read the file on screen: a text halfway written still gets help.
    private var asked: CheckedSpecs?

    public init(language: SpecLanguage) {
        self.init(language: language, check: Self.checkedApart)
    }

    init(language: SpecLanguage, check: @escaping Check) {
        self.language = language
        self.check = check
        (results, deliver) = AsyncStream.makeStream(bufferingPolicy: .bufferingNewest(1))
    }

    /// The version of Probata the app carries.
    public static func probataVersion() throws(SpecHelpFailure) -> String {
        try CheckedSpecs.probataVersion()
    }

    /// Checks a new version of the project, or leaves it for when the check under way ends. Only the
    /// last one left is checked.
    public func check(_ files: [SpecFile], onScreen path: String) {
        guard !isClosed else { return }
        waiting = Version(files: files, onScreen: path)
        guard !isChecking else { return }
        isChecking = true
        Task { await checkWhatWaits() }
    }

    /// What can be written at a place, in the order to offer it. Nothing before the first check ends.
    public func offers(at cursor: SpecCursor) throws(SpecHelpFailure) -> [SpecOffer] {
        try asked?.offers(at: cursor) ?? []
    }

    /// What the name at a place means, or nil where there is none.
    public func name(at cursor: SpecCursor) throws(SpecHelpFailure) -> SpecName? {
        try asked?.name(at: cursor)
    }

    /// What the project is made of, or nil before the first check ends.
    public func elements() async throws(SpecHelpFailure) -> SpecElements? {
        guard let latest else { return nil }
        return try await Self.elementsApart(of: latest)
    }

    /// Gives back the memory of the project and ends `results`.
    public func close() {
        isClosed = true
        waiting = nil
        latest = nil
        asked = nil
        deliver.finish()
    }

    private func checkWhatWaits() async {
        while let version = waiting {
            waiting = nil
            do throws(SpecHelpFailure) {
                let checked = try await check(version.files, language)
                keep(checked, onScreen: version.onScreen)
            } catch {
                send(.failed(error))
            }
        }
        isChecking = false
    }

    private func keep(_ checked: CheckedSpecs, onScreen path: String) {
        guard !isClosed else { return }
        latest = checked
        if checked.knows(path) || asked?.knows(path) != true {
            asked = checked
        }
        send(.checked(checked.problems))
    }

    private func send(_ result: CheckResult) {
        guard waiting == nil else { return }
        deliver.yield(result)
    }

    @concurrent
    private static func checkedApart(_ files: [SpecFile], _ language: SpecLanguage) async throws(SpecHelpFailure) -> CheckedSpecs {
        try CheckedSpecs(files, language: language)
    }

    @concurrent
    private static func elementsApart(of specs: CheckedSpecs) async throws(SpecHelpFailure) -> SpecElements {
        try specs.elements()
    }
}
