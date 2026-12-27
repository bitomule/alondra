// implements: node-calls/spec-tools
use serde_json::{Value, json};

/// The most items one answer lists.
const MOST_ITEMS: usize = 100;

/// What is not validated of the engine's report, narrowed to `component` and cut at 100 items.
pub(crate) fn short(mut report: Value, component: Option<&str>) -> Value {
    let of_component = |item: &Value| component.is_none_or(|wanted| match item.get("component").and_then(Value::as_str) {
        Some(found) => found == wanted,
        None => item["kind"] != "file" && item["subject"].as_str().is_some_and(|subject| subject.split('/').next() == Some(wanted)),
    });
    let mut items: Vec<Value> = match report["items"].take() {
        Value::Array(items) => items.into_iter().filter(|item| item["state"] != "valid" && of_component(item)).collect(),
        _ => vec![],
    };
    let total = items.len();
    items.truncate(MOST_ITEMS);
    let mut answer = json!({"status": report["status"].take(), "total": total, "items": items});
    if total > MOST_ITEMS {
        answer["omitted"] = json!(format!("{} more items are left; narrow the list with \"component\"", total - MOST_ITEMS));
    }
    for field in ["problems", "lint", "leftover"] {
        if report[field].as_array().is_some_and(|found| !found.is_empty()) {
            answer[field] = report[field].take();
        }
    }
    if answer["status"] == "pending" && total == 0 && component.is_some() {
        answer["status"] = json!("clean");
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(component: &str, rules: usize) -> Vec<Value> {
        (0..rules).map(|rule| json!({"subject": format!("{component}/rule-{rule}"), "component": component, "kind": "check", "state": "missing"})).collect()
    }

    // spec: node-calls/spec-tools/spec-validate-keeps-a-long-list-short [unit]
    #[test]
    fn a_long_list_keeps_its_first_hundred_items_and_counts_the_rest() {
        let mut items = left("billing", 250);
        items.push(json!({"subject": "billing/done", "component": "billing", "kind": "check", "state": "valid"}));

        let answer = short(json!({"status": "pending", "items": items.clone()}), None);

        assert_eq!(answer["total"], 250);
        assert_eq!(answer["items"].as_array().unwrap(), &items[..100]);
        assert!(answer["omitted"].as_str().unwrap().starts_with("150 more") && answer["omitted"].as_str().unwrap().contains("component"), "{answer}");
    }

    // spec: node-calls/spec-tools/spec-validate-narrowed-to-a-component [unit]
    #[test]
    fn a_component_lists_and_counts_only_its_items() {
        let items: Vec<Value> = left("billing", 2).into_iter().chain(left("shipping", 3)).collect();

        let answer = short(json!({"status": "pending", "items": items}), Some("billing"));

        assert_eq!(answer["total"], 2);
        assert!(answer["items"].as_array().unwrap().iter().all(|item| item["component"] == "billing"), "{answer}");
    }
}
