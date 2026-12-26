import Foundation
import XCTest

/// What the files that draw the map or keep its state may reach.
final class SpecMapBoundaryTests: XCTestCase {
    private static let folders = [
        "apple/Design/Sources/SpecMap", "apple/Features/Sources/SpecMap", "apple/iOS/UI/Sources/SpecMap", "apple/macOS/Workspace/SpecMap",
    ]

    // spec: spec-map-apps/boundary/never-calls-the-daemon [unit]
    func testTheFilesOfTheMapNeverReachTheNetwork() throws {
        let environment = ProcessInfo.processInfo.environment
        let root = URL(fileURLWithPath: try XCTUnwrap(environment["TEST_SRCDIR"])).appendingPathComponent(environment["TEST_WORKSPACE"] ?? "_main")
        for folder in Self.folders {
            let files = try FileManager.default.contentsOfDirectory(at: root.appendingPathComponent(folder), includingPropertiesForKeys: nil).filter { $0.pathExtension == "swift" }
            XCTAssertFalse(files.isEmpty, "no file of the map in \(folder)")
            for file in files {
                let source = try String(contentsOf: file, encoding: .utf8)
                for name in ["URLSession", "NWConnection", "OperationAPI", "ViewTransport"] {
                    XCTAssertFalse(source.contains(name), "\(file.lastPathComponent) uses \(name)")
                }
            }
        }
    }
}
