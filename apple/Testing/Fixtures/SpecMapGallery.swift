// implements: spec-map-apps
import AlondraContract
import Foundation

/// The screens the pull request shows of a task's specs, the same on both apps, and an invented shop
/// written in each language: the daemon's own examples keep the words of the specs in English.
enum SpecMapGallery {
    struct Scene {
        var name: String
        var view: SpecMapMac.View? = .plan
        var node: String?
        /// The map is open, on its summary when no node is named.
        var opensMap = false
        var requests = 0
        var showsList = false
        var opensDiagramsAsLists = false
        var phoneHeight = 1000.0
        var macHeight = 900.0
        var macSize: CGSize { showsList ? CGSize(width: 520, height: 620) : CGSize(width: 1100, height: macHeight) }
    }

    static let scenes = [
        Scene(name: "plan card with the summary of its specs", phoneHeight: 1400, macHeight: 1100),
        Scene(name: "summary of the map", opensMap: true, phoneHeight: 1400),
        Scene(name: "component", node: "component:billing", phoneHeight: 1150),
        Scene(name: "component with its diagram as a list", node: "component:billing", opensDiagramsAsLists: true, phoneHeight: 1150),
        Scene(name: "changed spec with its diff", node: SpecMapMac.refunds, phoneHeight: 1150),
        Scene(name: "changed scenario", node: SpecMapMac.full, phoneHeight: 1150),
        Scene(name: "new scenario, diagram and mockup", node: SpecMapMac.part, phoneHeight: 2000, macHeight: 1900),
        Scene(name: "bar with 2 requested changes", node: SpecMapMac.partial, requests: 2, phoneHeight: 1150),
        Scene(name: "list of requested changes", requests: 2, showsList: true, phoneHeight: 1150),
        Scene(name: "delivery card", view: .delivery, phoneHeight: 1150),
        Scene(name: "scenario of the delivery", view: .delivery, node: SpecMapMac.atOnce, phoneHeight: 1150, macHeight: 1100),
        Scene(name: "plan card without specs", view: nil, phoneHeight: 1450),
    ]

    static func mac(_ scene: Scene, spanish: Bool) throws -> SpecMapMac {
        try SpecMapMac(scene.view ?? .plan, spanish: spanish, taking: .done, requests: Array(SpecMapMac.three.prefix(scene.requests)), illustrated: true, invented: true)
    }

    static func planWithoutSpecs(spanish: Bool) throws -> ViewDocument {
        let data = try Data(contentsOf: Fixtures.directory().appendingPathComponent("card-delivery-plan\(spanish ? "-es" : "").json"))
        let told = tell(try JSONSerialization.jsonObject(with: data), spanish: spanish)
        return try ContractCodec.decode(ViewDocument.self, from: JSONSerialization.data(withJSONObject: told))
    }

    /// The view with every text a person reads told in the invented shop's words.
    static func tell(_ value: Any, spanish: Bool) -> Any {
        if let object = value as? [String: Any] {
            return object.reduce(into: [String: Any]()) { told, entry in
                told[entry.key] = names.contains(entry.key) ? entry.value : tell(entry.value, spanish: spanish)
            }
        }
        if let list = value as? [Any] { return list.map { tell($0, spanish: spanish) } }
        return (value as? String).map { say($0, spanish: spanish) } ?? value
    }

    private static let names: Set = ["id", "key", "kind", "type", "url", "node", "parent", "selected", "element", "icon", "tone", "change"]

    private static func say(_ text: String, spanish: Bool) -> String {
        if spanish, let cell = spanishCells[text] { return cell }
        return (spanish ? spanishWords : englishWords).reduce(text) { $0.replacingOccurrences(of: $1.0, with: $1.1) }
    }

    /// Whole cells of the tables: words too short to look for inside another text.
    private static let spanishCells = ["item": "artículo", "price": "precio", "Lamp": "Lámpara", "paid": "pagado", "refunded": "devuelto"]

    /// The wide line of the diff, which scrolls, is short enough here to be read whole on a phone.
    private static let englishWords = [
        (", by email and in the list of their orders", ""),
        ("the customer receives", "they get"),
        ("Body 0", "Support refunds part of an order by hand today."),
        ("Body 2", "Customers can now get part of an order back."),
    ]

    private static let spanishWords = [
        (", by email and in the list of their orders", ""),
        ("  Scenario: ", "  Escenario: "),
        ("    Given ", "    Dado "),
        ("    When ", "    Cuando "),
        ("    Then ", "    Entonces "),
        ("Feature: ", "Característica: "),
        ("Body 0", "Hoy soporte devuelve parte de un pedido a mano."),
        ("Body 2", "Los clientes ya pueden recuperar parte de un pedido."),
        ("Customers get back part of what they paid.", "Los clientes recuperan parte de lo que pagaron."),
        ("Point 1: refund part of an order", "Punto 1: devolver parte de un pedido"),
        ("Point 2: keep the ledger in sync", "Punto 2: mantener al día el libro de cuentas"),
        ("Partial refunds", "Devolver parte"),
        ("Two refunds at the same time", "Dos devoluciones a la vez"),
        ("A refund never exceeds what is left", "Una devolución nunca supera lo que queda"),
        ("Refund in full", "Devolución completa"),
        ("Refund in part", "Devolución de una parte"),
        ("Refund asked", "Piden devolución"),
        ("Refunds", "Devoluciones"),
        ("Receipt by email", "Recibo por correo"),
        ("Receipts", "Recibos"),
        ("Part of an order", "Parte de un pedido"),
        ("Say who can ask for one", "Di quién puede pedir una"),
        ("Name the fees too", "Nombra también las comisiones"),
        ("a paid order of 30 EUR", "un pedido pagado de 30 EUR"),
        ("the order is refunded", "se devuelve el pedido"),
        ("the customer receives 30 EUR and a receipt", "recibe 30 EUR y un recibo"),
        ("the customer receives 30 EUR", "recibe 30 EUR"),
        ("the customer receives 10 EUR", "recibe 10 EUR"),
        ("10 EUR are asked back", "se piden 10 EUR"),
        ("the refund is refused", "la devolución se rechaza"),
        ("the order is paid", "se paga el pedido"),
        ("a receipt is sent", "se envía un recibo"),
        ("the shop is open", "la tienda está abierta"),
        ("nothing was refunded yet", "aún no se ha devuelto nada"),
        ("10 EUR are refunded", "se devuelven 10 EUR"),
        ("20 EUR are left", "quedan 20 EUR"),
        ("two refunds arrive together", "llegan dos devoluciones juntas"),
        ("only one is paid", "solo se paga una"),
        ("the code changed since it was checked", "el código cambió desde que se comprobó"),
        ("An order **never** pays back more than it took.", "Un pedido **nunca** devuelve más de lo que cobró."),
        ("Anything left?", "¿Queda algo?"),
        ("|yes|", "|sí|"),
        ("Pay it back", "Devolverlo"),
        ("Refuse it", "Rechazarla"),
        ("Approve the plan to index Redraft's whole library", "Aprobar el plan para indexar toda la fototeca"),
        ("Index the whole library", "Indexar toda la fototeca"),
        ("Store each photo's feature print in Core Data, next to what users have today", "Guardar la huella de cada foto en Core Data, junto a lo que ya tiene cada persona"),
        ("Index changes in the background with the library's change history", "Indexar los cambios en segundo plano con el historial de la fototeca"),
        ("Show indexing progress on the home screen", "Mostrar el avance en la pantalla de inicio"),
        ("The research found it viable. Approving it creates the tasks that build it; the report is beside it.", "El estudio lo ve viable. Al aprobarlo se crean las tareas que lo construyen; el informe está al lado."),
        ("Redraft: analyse the whole library at once", "Reescribir: analizar toda la fototeca a la vez"),
        ("Findings", "Conclusiones"),
        ("3 steps", "3 pasos"),
    ]
}
