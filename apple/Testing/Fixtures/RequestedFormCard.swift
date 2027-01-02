import AlondraContract
import Foundation

/// An MCP server's request for input as the daemon sends it, with a form of every kind of field.
enum RequestedFormCard {
    static func document(_ base: ViewDocument) throws -> ViewDocument {
        var object = try JSONSerialization.jsonObject(with: ContractCodec.encode(base)) as! [String: Any]
        var sections = object["sections"] as! [[String: Any]]
        let index = sections.firstIndex { ($0["items"] as? [[String: Any]])?.first?["type"] as? String == "card" }!
        var items = sections[index]["items"] as! [[String: Any]]
        var card = items[0]
        let need = "Set up the calendar sync"
        card["need"] = need; card["title"] = need
        card["why"] = "The **calendar** MCP server asks for these details to go on with the task."
        card["subtitle"] = card["why"]
        card["eyebrow"] = ["text": "Provide", "tone": "accent"]
        if var actions = card["actions"] as? [[String: Any]] {
            for i in actions.indices {
                let accept = actions[i]["option_id"] as? String == "accept"
                actions[i]["label"] = accept ? "Accept" : "Decline"
            }
            card["actions"] = actions
        }
        card.removeValue(forKey: "reply")
        card["form"] = ["fields": [
            ["name": "email", "title": "Account email", "required": true,
             "kind": ["kind": "text", "format": "email"]],
            ["name": "days", "title": "Days to look back",
             "description": "How many days of events it copies the first time.",
             "required": true, "kind": ["kind": "number", "integer": true, "minimum": 1, "maximum": 90, "default": 30]],
            ["name": "calendar", "title": "Calendar", "required": true,
             "kind": ["kind": "choice", "options": [["value": "work", "title": "Work"],
                                                    ["value": "home", "title": "Home"]], "default": "work"]],
            ["name": "include", "title": "What to copy",
             "kind": ["kind": "choices", "options": [["value": "events", "title": "Events"],
                                                     ["value": "reminders", "title": "Reminders"]],
                      "default": ["events"]]],
            ["name": "remember", "title": "Remember this account", "kind": ["kind": "boolean", "default": true]],
        ]]
        items[0] = card
        sections[index]["items"] = items
        object["sections"] = sections
        return try ContractCodec.decode(ViewDocument.self, from: JSONSerialization.data(withJSONObject: object))
    }
}
