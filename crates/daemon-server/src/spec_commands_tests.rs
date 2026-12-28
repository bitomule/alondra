//! The commands of the nodes of a Probata map, over the texts of a small project.
use crate::spec_commands::{run, Done, Refused, Texts};
use alondra_core::text::Lang;
use alondra_domain_model::specs::handle;
use alondra_view_model::spec_editor::SpecOpen;

const REFUNDS: &str = "specs/billing/refunds.feature";
const DECISION: &str = "specs/billing/adr/never-exceeds.md";

const FEATURE: &str = "@spec:billing.refunds\n@decision:never-exceeds\nFeature: Refunds\n  Money goes back.\n\n  # written by hand\n  Scenario: Refund in full\n    When the order is refunded\n    Then the customer is paid, unlike [[refunds/refund-in-part]]\n\n  Scenario: Refund in part\n    When a part is refunded\n    Then the customer is paid\n\n  @id:part\n  Scenario: Refund by hand\n    When a person refunds\n    Then the customer is paid\n";

const SHIPPING: &str = "specs/shipping/shipping.feature";
const SHIPPING_TOML: &str = "specs/shipping/shipping.toml";
const SHIPPING_FEATURE: &str = "@spec:shipping.shipping\n@decision:billing/never-exceeds\nFeature: Shipping\n  See [[billing/refunds]] and [[billing/refunds/refund-in-part]].\n\n  Scenario: Ship\n    Crosses: billing/api/charge, billing/label\n\n    When it ships\n    Then it arrives\n";
const PROJECT: &str = "specs/probata.toml";
const PROJECT_SETTINGS: &str = "[method.unit]\nuses = \"bazel/test\"\n\n[runner.unit]\npath = \"billing/run\"\ninputs = [\"billing/**\", \"billing\"]\n";
const SHIPPING_SETTINGS: &str = "depends = [\n  \"billing\", # billing's own\n]\nexempt = [\"billing/README.md\", \"billing\", 'billing.lock']\n\n[term.refund]\nsays = \"Money given back by billing, see [[billing/refunds]] and [[billing/refunds/refund-in-part]]\"\n\n[boundary.label]\nconsumers = ['billing', { outside = \"billing\" }]\nwriters = [\"billing\"]\noperations = [\"billing\"]\ncontract = \"billing/label.json\"\n";

fn texts() -> Texts {
    [
        (REFUNDS, FEATURE),
        (DECISION, "---\ntitle: A refund never exceeds what is left\ncomponent: billing\n---\n\nText.\ncomponent: billing\nApplies to: billing/README.md\n"),
        (SHIPPING, SHIPPING_FEATURE),
        (SHIPPING_TOML, SHIPPING_SETTINGS),
        (PROJECT, PROJECT_SETTINGS),
    ].into_iter().map(|(path, text)| (path.to_owned(), text.to_owned())).collect()
}

fn on(op: &str, node: &str, option: &str, title: &str) -> Result<Done, Refused> {
    run("specs", &texts(), op, &handle(node), option, title)
}

fn written<'a>(done: &'a Done, path: &str) -> &'a str {
    done.changes.get(path).and_then(Option::as_deref).unwrap_or_else(|| panic!("{path} is not written: {:?}", done.changes.keys()))
}

fn preview(node: &str) -> SpecOpen {
    SpecOpen::Preview { node: node.into() }
}

fn editor(path: &str, line: u32) -> SpecOpen {
    SpecOpen::Editor { path: path.into(), line }
}

// spec: task-specs-screen/edits-on-the-map/add-inside [unit]
#[test]
fn adding_writes_the_smallest_piece_and_opens_the_editor_on_it() {
    let scenario = on("add", "spec:billing/refunds", "scenario", "Refund twice").unwrap();
    let text = written(&scenario, REFUNDS);
    assert_eq!(text.strip_prefix(FEATURE), Some("\n  Scenario: Refund twice\n    When\n    Then\n"));
    let when = text.lines().count() as u32 - 1;
    assert_eq!(scenario.open, editor(REFUNDS, when));
    let spec = on("add", "component:billing", "spec", "Refund twice").unwrap();
    assert_eq!(written(&spec, "specs/billing/refund-twice.feature"), "@spec:billing.refund-twice\nFeature: Refund twice\n  \n");
    assert_eq!(spec.open, editor("specs/billing/refund-twice.feature", 3));
    let decision = on("add", "component:billing", "decision", "Refund twice").unwrap();
    let text = written(&decision, "specs/billing/adr/refund-twice.md");
    assert!(text.contains("title: Refund twice\ncomponent: billing\n"), "{text}");
    assert_eq!(decision.open, editor("specs/billing/adr/refund-twice.md", text.lines().count() as u32));
    assert!(text.ends_with("---\n\n"), "the last line is the empty body: {text}");
    let component = on("add", "components", "component", "Refund twice").unwrap();
    assert!(written(&component, "specs/refund-twice/refund-twice.feature").contains("Feature: Refund twice"));
    assert_eq!(component.open, editor("specs/refund-twice/refund-twice.feature", 3));
}

// spec: task-specs-screen/edits-on-the-map/rename [unit]
#[test]
fn renaming_changes_the_name_and_every_reference_to_it() {
    let scenario = on("rename", "scenario:billing/refunds/refund-in-part", "", "Refund a part").unwrap();
    assert_eq!(
        written(&scenario, REFUNDS),
        FEATURE.replace("Scenario: Refund in part", "Scenario: Refund a part").replace("[[refunds/refund-in-part]]", "[[refunds/refund-a-part]]")
    );
    for (path, text) in [(SHIPPING, SHIPPING_FEATURE), (SHIPPING_TOML, SHIPPING_SETTINGS)] {
        assert_eq!(written(&scenario, path), text.replace("[[billing/refunds/refund-in-part]]", "[[billing/refunds/refund-a-part]]"));
    }
    assert_eq!(scenario.open, preview("scenario:billing/refunds/refund-a-part"));
    let tagged = on("rename", "scenario:billing/refunds/part", "", "Refund a part").unwrap();
    assert_eq!(written(&tagged, REFUNDS), FEATURE.replace("Scenario: Refund by hand", "Scenario: Refund a part"));
    let decision = on("rename", "decision:billing/never-exceeds", "", "Refund what is left").unwrap();
    assert_eq!(decision.changes.get(DECISION), Some(&None));
    assert_eq!(decision.open, preview("decision:billing/refund-what-is-left"));
    assert_eq!(
        written(&decision, "specs/billing/adr/refund-what-is-left.md"),
        "---\ntitle: Refund what is left\ncomponent: billing\n---\n\nText.\ncomponent: billing\nApplies to: billing/README.md\n"
    );
    assert_eq!(written(&decision, REFUNDS), FEATURE.replace("@decision:never-exceeds", "@decision:refund-what-is-left"));
    assert_eq!(written(&decision, SHIPPING), SHIPPING_FEATURE.replace("@decision:billing/never-exceeds", "@decision:billing/refund-what-is-left"));
    let component = on("rename", "component:billing", "", "payments").unwrap();
    assert_eq!(component.changes.get(REFUNDS), Some(&None));
    assert_eq!(written(&component, "specs/payments/refunds.feature"), FEATURE.replace("@spec:billing.refunds", "@spec:payments.refunds"));
    assert_eq!(component.changes.get(DECISION), Some(&None));
    assert_eq!(
        written(&component, "specs/payments/adr/never-exceeds.md"),
        "---\ntitle: A refund never exceeds what is left\ncomponent: payments\n---\n\nText.\ncomponent: billing\nApplies to: billing/README.md\n"
    );
    assert_eq!(
        written(&component, SHIPPING),
        "@spec:shipping.shipping\n@decision:payments/never-exceeds\nFeature: Shipping\n  See [[payments/refunds]] and [[payments/refunds/refund-in-part]].\n\n  Scenario: Ship\n    Crosses: payments/api/charge, billing/label\n\n    When it ships\n    Then it arrives\n"
    );
    assert_eq!(
        written(&component, SHIPPING_TOML),
        "depends = [\n  \"payments\", # billing's own\n]\nexempt = [\"billing/README.md\", \"billing\", 'billing.lock']\n\n[term.refund]\nsays = \"Money given back by billing, see [[payments/refunds]] and [[payments/refunds/refund-in-part]]\"\n\n[boundary.label]\nconsumers = ['payments', { outside = \"billing\" }]\nwriters = [\"payments\"]\noperations = [\"billing\"]\ncontract = \"billing/label.json\"\n"
    );
    assert_eq!(component.changes.get(PROJECT), None, "the paths of the code keep the name of its folder");
    assert_eq!(component.open, preview("component:payments"));
}

// spec: task-specs-screen/edits-on-the-map/rename-refused [unit]
#[test]
fn a_name_that_cannot_be_is_refused() {
    for (title, refused, message) in [
        ("Refund in part", Refused::Taken, "Another one here already has that name"),
        ("···", Refused::NoName, "A name needs at least one letter or digit"),
    ] {
        let found = on("rename", "scenario:billing/refunds/refund-in-full", "", title).unwrap_err();
        assert_eq!((&found, found.message(Lang::En)), (&refused, message));
    }
}

// spec: task-specs-screen/edits-on-the-map/take-out [unit]
#[test]
fn taking_out_removes_only_that() {
    let scenario = on("out", "scenario:billing/refunds/part", "", "").unwrap();
    let text = written(&scenario, REFUNDS);
    assert!(!text.contains("Refund by hand") && !text.contains("@id:part"), "{text}");
    assert!(FEATURE.starts_with(text), "{text}");
    assert_eq!(scenario.open, preview("scenario:billing/refunds/part"));
    for (id, piece) in [
        ("refund-in-full", "  # written by hand\n  Scenario: Refund in full\n    When the order is refunded\n    Then the customer is paid, unlike [[refunds/refund-in-part]]\n\n"),
        ("refund-in-part", "  Scenario: Refund in part\n    When a part is refunded\n    Then the customer is paid\n\n"),
    ] {
        assert_eq!(FEATURE.matches(piece).count(), 1, "{id}");
        let followed = on("out", &format!("scenario:billing/refunds/{id}"), "", "").unwrap();
        assert_eq!(written(&followed, REFUNDS), FEATURE.replace(piece, ""), "{id}");
    }
    let component = on("out", "component:billing", "", "").unwrap();
    assert_eq!(component.changes, [(DECISION.to_owned(), None), (REFUNDS.to_owned(), None)].into());
    assert_eq!(component.open, preview("component:billing"));
    let decision = on("out", "decision:billing/never-exceeds", "", "").unwrap();
    assert_eq!(decision.changes, [(DECISION.to_owned(), None)].into());
    assert_eq!(decision.open, preview("decision:billing/never-exceeds"));
}

// spec: task-specs-screen/edits-on-the-map/decision-replaced [unit]
#[test]
fn replacing_a_decision_adds_one_that_supersedes_it() {
    let done = on("replace", "decision:billing/never-exceeds", "", "Refunds may exceed").unwrap();
    let path = "specs/billing/adr/refunds-may-exceed.md";
    let text = written(&done, path);
    assert!(text.contains("title: Refunds may exceed\n") && text.contains("supersedes: never-exceeds\n"), "{text}");
    assert_eq!(done.changes.len(), 1);
    assert_eq!(done.open, editor(path, text.lines().count() as u32));
    assert!(text.ends_with("---\n\n"), "the last line is the empty body: {text}");
}

// spec: task-specs-screen/edits-on-the-map/commands-keep-the-text [unit]
#[test]
fn a_command_changes_only_its_piece_of_the_text() {
    let done = on("rename", "scenario:billing/refunds/refund-in-full", "", "Refund it all").unwrap();
    assert_eq!(written(&done, REFUNDS), FEATURE.replace("Scenario: Refund in full", "Scenario: Refund it all"));
    assert_eq!(done.changes.len(), 1);
}

// spec: task-specs-screen/large-maps/edited-on-a-moved-scenario [unit]
#[test]
fn a_command_the_map_holds_once_works_on_the_selected_element() {
    for (op, element, option, title) in [
        ("rename", "scenario:billing/refunds/refund-in-part", "", "Refund a part"),
        ("out", "scenario:billing/refunds/refund-in-part", "", ""),
        ("add", "spec:billing/refunds", "scenario", "Refund twice"),
        ("replace", "decision:billing/never-exceeds", "", "Hold it for a day"),
        ("add", "component:shipping", "spec", "Refund twice"),
    ] {
        let target = crate::spec_commands::target_of("shortened", element);
        assert_eq!(run("specs", &texts(), op, &target, option, title).unwrap(), on(op, element, option, title).unwrap(), "{op} {element}");
    }
}
