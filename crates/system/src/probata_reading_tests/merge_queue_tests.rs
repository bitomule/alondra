use super::*;
use crate::probata_changes::changes;

// spec: merge-queue/queue/component-of-a-changed-file [unit]
#[test]
fn the_component_of_a_changed_file_comes_from_what_the_project_says_of_it() {
    let project = Project::new();
    let code = |reference: &str| format!("// {}{reference}\nfn code() {{}}\n", "implements: ");
    for (path, text) in [
        ("specs/shipping/shipping.feature", "Feature: Shipping\n\n  @unit\n  Scenario: Label carries the address\n    When the label is printed\n    Then it carries the address\n".to_owned()),
        ("specs/invoices/invoices.feature", "Feature: Invoices\n\n  @unit\n  Scenario: Totals add up\n    When the invoice is totalled\n    Then the lines add up\n".to_owned()),
        ("src/old.rs", code("billing")),
    ] {
        write(&project.root, path, &text);
    }
    let base = commit(&project.root, "Three components");
    let label_test = format!("// {}shipping/label-carries-the-address [unit]\nfn label() {{}}\n", "spec: ");
    let cases: [(&str, Option<String>, &[&str], bool); 8] = [
        ("src/tax.rs", Some(code("billing/refund-what-is-left")), &["billing"], false),
        ("tests/label_test.rs", Some(label_test), &["shipping"], false),
        ("src/old.rs", None, &["billing"], false),
        ("specs/invoices/totals.md", Some("Totals\n".into()), &["invoices"], false),
        ("state/rates.txt", Some("2.0\n".into()), &["billing"], false),
        ("Cargo.lock", Some("version = 4\n".into()), &[], false),
        ("specs/probata.toml", Some(format!("{METHODS}\n")), &[], true),
        ("tools/report.py", Some("print()\n".into()), &[], true),
    ];
    for (path, text, components, unplaced) in cases {
        git(&project.root, &["reset", "-q", "--hard", &base]);
        match text {
            Some(text) => write(&project.root, path, &text),
            None => std::fs::remove_file(project.root.join(path)).unwrap(),
        }
        let head = commit(&project.root, path);
        let found = changes(&project.root, &head, &base).expect("the changes are read");
        assert_eq!((found.changed.iter().map(String::as_str).collect::<Vec<_>>(), found.unplaced), (components.to_vec(), unplaced), "{path}");
    }
}
