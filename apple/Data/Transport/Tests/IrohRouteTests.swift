@testable import AlondraTransport
import Foundation
import Testing

struct IrohRouteTests {
    /// iroh fails the whole dial over one address it cannot read.
    @Test func onlyAddressesIrohReadsAreKept() {
        let route = IrohRoute(addresses: ["192.0.2.7:4433", "[2001:db8::7]:4433", "mac.local:4433", "192.0.2.7", "192.0.2.7:0",
                                          "2001:db8::7:4433", "[fe80::1%en0]:4433", "10.1:4433", ""])
        #expect(route.addresses == ["192.0.2.7:4433", "[2001:db8::7]:4433"])
    }

    @Test func theNewestComeFirstAndTheOldestLeave() {
        var route = IrohRoute(addresses: (1...12).map { "192.0.2.\($0):4433" })
        route.learn(["192.0.2.5:4433", "192.0.2.99:4433"])
        #expect(route.addresses.count == IrohRoute.maxAddresses)
        #expect(route.addresses.prefix(3) == ["192.0.2.5:4433", "192.0.2.99:4433", "192.0.2.1:4433"])
        #expect(!route.addresses.contains("192.0.2.12:4433"))
    }

    @Test func aPairingSavedBeforeThereWereRoutesStillReads() throws {
        #expect(try JSONDecoder().decode(IrohRoute.self, from: Data("{}".utf8)) == IrohRoute())
        let route = IrohRoute(relay: URL(string: "https://iroh.example.com"), addresses: ["192.0.2.7:4433"])
        #expect(try JSONDecoder().decode(IrohRoute.self, from: JSONEncoder().encode(route)) == route)
    }
}
