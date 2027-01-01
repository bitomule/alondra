// implements: settings-screen

/// What the screens of `Fixtures.clientScreen` read in every app, in the order they are read.
enum ClientScreenTexts {
    struct Screen: Sendable {
        var name: String
        var code: String
        var reads: [String]
        /// The buttons of the screen, all of them.
        var buttons: [String] = []
    }

    static let programs = [
        Screen(name: "programs to update", code: "en", reads: [
            "Claude Code", "2.1.350 → 2.1.358", "Preparing the update…",
            "Codex", "0.163.0 · 0.180.0 available, with GPT-9 Nova",
            "Antigravity", "1.6.2 → 1.6.4", "Updates when 1 turn ends",
        ], buttons: ["Cancel", "Update", "Cancel", "Turn on", "Check now"]),
        Screen(name: "programs updated", code: "en", reads: [
            "Claude Code", "Updated from 2.1.350 to 2.1.358",
            "Codex", "0.163.0 · Not updated: No space left on the disk",
            "Antigravity", "1.6.2 → 1.6.4", "Updating…",
        ], buttons: ["Retry", "Turn on", "Check now"]),
        Screen(name: "programs to update", code: "es", reads: [
            "Claude Code", "2.1.350 → 2.1.358", "Preparando la actualización…",
            "Codex", "0.163.0 · 0.180.0 disponible, con GPT-9 Nova",
            "Antigravity", "1.6.2 → 1.6.4", "Se actualiza cuando acabe 1 turno",
        ], buttons: ["Cancelar", "Actualizar", "Cancelar", "Activar", "Comprobar ahora"]),
        Screen(name: "programs updated", code: "es", reads: [
            "Claude Code", "Actualizado de la 2.1.350 a la 2.1.358",
            "Codex", "0.163.0 · No se actualizó: No space left on the disk",
            "Antigravity", "1.6.2 → 1.6.4", "Actualizando…",
        ], buttons: ["Reintentar", "Activar", "Comprobar ahora"]),
    ]

    static let programsLine = [
        Screen(name: "programs line", code: "en", reads: ["Settings", "Codex 0.180.0 available"]),
        Screen(name: "programs line", code: "es", reads: ["Ajustes", "Codex 0.180.0 disponible"]),
    ]

    static let modelPrices = [
        Screen(name: "model prices", code: "en", reads: [
            "Update automatically", "On", "Turn off", "Last check", "Up to date · 2 h ago", "Update now",
            "Recent changes", "GPT-9 Nova: new, $2.00 in · $10.00 out", "Opus 5.6: from $4.00 and $20.00 to $3.00 and $15.00",
            "Prices per million tokens", "Opus 5.6", "$3.00 in · $15.00 out · corrected by Alondra", "GPT-6.1 Sol", "$1.25 in · $10.00 out · LiteLLM",
            "GPT-9 Nova", "$2.00 in · $10.00 out · your price", "Gemini 4 Neon", "No price",
        ], buttons: ["Turn off", "Update now"]),
        Screen(name: "model prices", code: "es", reads: [
            "Actualizar automáticamente", "Activado", "Desactivar", "Última comprobación", "Al día · hace 2 h", "Actualizar ahora",
            "Cambios recientes", "GPT-9 Nova: nuevo, 2,00 $ entrada · 10,00 $ salida", "Opus 5.6: de 4,00 $ y 20,00 $ a 3,00 $ y 15,00 $",
            "Precios por millón de tokens", "Opus 5.6", "3,00 $ entrada · 15,00 $ salida · corregido por Alondra", "GPT-6.1 Sol", "1,25 $ entrada · 10,00 $ salida · LiteLLM",
            "GPT-9 Nova", "2,00 $ entrada · 10,00 $ salida · tu precio", "Gemini 4 Neon", "Sin precio",
        ], buttons: ["Desactivar", "Actualizar ahora"]),
    ]

    static let estimatedCost = [
        Screen(name: "estimated cost", code: "en", reads: ["Cost", "$3.80 · estimated"]),
        Screen(name: "estimated cost", code: "es", reads: ["Coste", "3,80 $ · estimado"]),
    ]

    /// How a diagram reads once it is drawn, before its steps. The app words it in the language of its
    /// process, English in the tests, and not in that of the screen.
    static let drawnDiagram = "Flowchart"

    /// A table is drawn as columns where they fit. Where they do not, each row is a card that names its
    /// values by their column and leaves out the heading of the first one.
    struct Table: Sendable {
        enum Drawing { case columns, cards }
        var headings: [String]
        var rows: [[String]]

        func reads(_ drawing: Drawing) -> [String] {
            switch drawing {
            case .columns: headings + rows.flatMap(\.self)
            case .cards: rows.flatMap { row -> [String] in [row[0]] + zip(headings, row).dropFirst().flatMap { [$0.0, $0.1] } }
            }
        }
    }

    static func changeCard(_ drawing: Table.Drawing) -> [Screen] {
        let english = Table(headings: ["Case", "Before", "After"], rows: [
            ["40 quiet pull requests", "4 calls an hour", "8 calls an hour"], ["A pull request that changes", "Every 15 minutes", "As soon as it changes"],
        ]).reads(drawing)
        let spanish = Table(headings: ["Caso", "Antes", "Después"], rows: [
            ["40 pull requests quietas", "4 llamadas por hora", "8 llamadas por hora"], ["Una pull request con cambios", "Cada 15 minutos", "En cuanto cambia"],
        ]).reads(drawing)
        return [
            Screen(name: "change card", code: "en", reads: [
                "Alondra reads GitHub more often when many pull requests are open", "The agent's explanation, not taken from the specs",
            ] + english + [
                drawnDiagram, "Why", "With 4 calls an hour a merged pull request stayed up to 15 minutes in the inbox",
                "Technical note: The reads of each repository go together in one request",
            ]),
            Screen(name: "change card", code: "es", reads: [
                "Alondra lee GitHub más a menudo cuando hay muchas pull requests abiertas", "Explicación del agente, no sale de las specs",
            ] + spanish + [
                drawnDiagram, "Por qué", "Con 4 llamadas por hora, una pull request fusionada seguía hasta 15 minutos en la bandeja",
                "Nota técnica: Las lecturas de cada repositorio se juntan en una sola petición",
            ]),
        ]
    }

    /// Drawn as a table and a diagram, none of this is read.
    static let rawMarkdown = ["| ---", "```", "flowchart LR", "flowchart TD", "-->"]

    /// The list of own decisions: what ends the summary over it, its title, its entries, and the words of a departure.
    struct OwnDecisions: Sendable {
        var code: String
        var summary: String
        var reads: [String]
        var departs: String
    }

    static let ownDecisions = [
        OwnDecisions(code: "en", summary: "Refunds can be partial", reads: [
            "What the agent decided without asking you", "The agent says so; Alondra has not checked it",
            "The button reads “Refund a part”", "The plan gave no text",
            "Departs from the plan: The history shows 20 refunds", "Opening all of them was slow",
        ], departs: "Departs from the plan"),
        OwnDecisions(code: "es", summary: "Se puede devolver una parte de un pedido", reads: [
            "Lo que el agente decidió sin preguntarte", "Lo dice el agente; Alondra no lo ha comprobado",
            "El botón dice «Devolver una parte»", "El plan no daba el texto",
            "Se aparta del plan: El historial muestra 20 devoluciones", "Abrirlas todas tardaba",
        ], departs: "Se aparta del plan"),
    ]

    /// The card of a delivery with 26 scenarios, from its summary to the last of its sections, and how
    /// many scenarios of its spec are in each state.
    struct Delivery: Sendable {
        var code: String
        var reads: [String]
        var states: [String: Int]
    }

    static let deliveries = [
        Delivery(code: "en", reads: ["Before", "After", drawnDiagram, "Why", "What changes for you", "Specs · 23 validated · 3 not validated", "Context"],
                 states: ["Validated": 21, "Not validated": 3, "By judgment": 2]),
        Delivery(code: "es", reads: ["Antes", "Después", drawnDiagram, "Por qué", "Qué cambia para ti", "Specs · 23 validados · 3 sin validar", "Contexto"],
                 states: ["Validado": 21, "Sin validar": 3, "Por juicio": 2]),
    ]

    /// The specs of a task as its detail opens them. They are the project's own words, so they read the same in both languages.
    static let specs = [
        "Partial refunds", "Any amount up to what is left of the order comes back.",
        "Part of an order", "a paid order of 30 EUR", "10 EUR are refunded", "the customer receives 10 EUR",
        "The rest of an order", "an order with 20 EUR left", "20 EUR are refunded", "nothing is left to refund",
        "Refunds", "Full refund", "a paid order of 40 EUR", "the order is refunded", "the customer receives 40 EUR",
    ]
    static let gherkin = ["@id:", "@alondra", "Feature:", "Scenario:"]

    /// Each card of a stack, from the bottom to the top, in Spanish.
    struct StackCard: Sendable {
        var name: String
        var reads: [String]
        /// The button that merges it; the accepted one has none.
        var merge: String?
    }

    static let leave = "Cerrar sin hacer merge"
    static let stack = [
        StackCard(name: "card-stack-1-es", reads: ["Add the parser", "1 de 3 en la pila"], merge: "Squash y merge"),
        StackCard(name: "card-stack-2-es", reads: ["Use the parser", "Depende de #2 · Add the parser", "2 de 3 en la pila", "En cola: se fusiona después de #2"]),
        StackCard(name: "card-stack-3-es", reads: ["Document the parser", "Depende de #3 · Use the parser", "3 de 3 en la pila"], merge: "Hacer merge después de #3"),
    ]

    static let ended = ["Refund part of an order", "Export the orders to CSV", "Search the orders by city"]
    static let endedAt = ["2026-11-30T07:00:00Z", "2026-11-28T10:00:00Z", "2026-11-25T10:00:00Z"]
    static let endedGroups = [
        Screen(name: "ended groups", code: "en", reads: ["Delivered (3)", "Cancelled (2)"]),
        Screen(name: "ended groups", code: "es", reads: ["Entregadas (3)", "Canceladas (2)"]),
    ]

    /// How each example of `Fixtures.summaries` opens: what changes, its table, its diagram and why.
    static func summaries(_ drawing: Table.Drawing) -> [(name: String, reads: [String])] {
        let table = Table(headings: ["Caso", "Antes", "Después"], rows: [
            ["Devolver 10 € de 30 €", "No se puede", "Devuelve 10 €"], ["Pedir más de lo que queda", "No se puede", "Dice cuánto queda"],
        ]).reads(drawing)
        let summary = ["Se puede devolver una parte de un pedido"] + table + [drawnDiagram, "Por qué", "Hoy hay que devolver el pedido entero y volver a cobrar el resto"]
        return [
            ("plan con specs", summary),
            ("specs del plan", ["Explicación del agente, no sale de las specs"] + summary),
            ("plan sin specs", [
                "Quien compra recibirá un correo en cuanto su pedido salga del almacén.",
                "Hoy solo se entera si entra a mirarlo, y soporte responde esa pregunta a mano.", drawnDiagram,
            ]),
            ("resultado", summary),
        ]
    }

    /// One flowchart with an unmarked, an added, a changed and a removed box, and an added and a removed arrow.
    static let marks = """
    flowchart LR
        A[Orders] --> B["~ Payments"]:::changed
        B -- "+" --> C["+ Refunds"]:::added
        B -- "−" --> D["− Old log"]:::removed
        classDef added fill:#d7f5dd
        classDef changed fill:#fff0c2
        classDef removed fill:#ffdcd9
    """

    /// The key section of an Antigravity account, whose field is empty and secure.
    struct KeyScreen: Sendable {
        var code: String
        var account: String
        /// What the daemon said once a key was saved.
        var saved: String?
        var field: String
        var reads: [String]
        var buttons: [String]
    }

    private static let keptByAlondra = "Alondra keeps it in a file only you can read, and gives it only to this account's agy"
    private static let guardadaPorAlondra = "Alondra la guarda en un archivo que solo tú puedes leer y solo se la da al agy de esta cuenta"

    static let keys = [
        KeyScreen(code: "en", account: "studio", field: "Gemini API key", reads: ["Status", "Key set", keptByAlondra], buttons: ["Replace key", "Remove key"]),
        KeyScreen(code: "en", account: "fresh", field: "Gemini API key", reads: ["Status", "No key", keptByAlondra], buttons: ["Set key"]),
        KeyScreen(code: "en", account: "studio", saved: "Key saved", field: "Gemini API key",
                  reads: ["Status", "Key set", keptByAlondra, "Key saved", "Account check", "Signed in"], buttons: ["Replace key", "Remove key"]),
        KeyScreen(code: "es", account: "studio", field: "Clave de API de Gemini", reads: ["Estado", "Clave puesta", guardadaPorAlondra], buttons: ["Cambiar clave", "Quitar clave"]),
        KeyScreen(code: "es", account: "lab", field: "Clave de Agent Platform", reads: ["Estado", "Sin clave", guardadaPorAlondra], buttons: ["Poner clave"]),
        KeyScreen(code: "es", account: "studio", saved: "Clave guardada", field: "Clave de API de Gemini",
                  reads: ["Estado", "Clave puesta", guardadaPorAlondra, "Clave guardada", "Comprobación de la cuenta", "Con sesión"], buttons: ["Cambiar clave", "Quitar clave"]),
    ]

    static let keyButtons = Set(keys.flatMap(\.buttons))
}
