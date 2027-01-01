use super::*;
use crate::probata_changes::changes;

// spec: merge-queue/queue/component-of-a-changed-file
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
    let label_test = format!("// {}shipping/label-carries-the-address\nfn label() {{}}\n", "spec: ");
    let cases: [(&str, Option<String>, &[&str], Option<&str>); 8] = [
        ("src/tax.rs", Some(code("billing/refund-what-is-left")), &["billing"], None),
        ("tests/label_test.rs", Some(label_test), &["shipping"], None),
        ("src/old.rs", None, &["billing"], None),
        ("specs/invoices/totals.md", Some("Totals\n".into()), &["invoices"], None),
        ("state/rates.txt", Some("2.0\n".into()), &["billing"], None),
        ("Cargo.lock", Some("version = 4\n".into()), &[], None),
        ("specs/probata.toml", Some(format!("{METHODS}\n")), &[], Some("specs/probata.toml")),
        ("tools/report.py", Some("print()\n".into()), &[], None),
    ];
    for (path, text, components, everything) in cases {
        git(&project.root, &["reset", "-q", "--hard", &base]);
        match text {
            Some(text) => write(&project.root, path, &text),
            None => std::fs::remove_file(project.root.join(path)).unwrap(),
        }
        let head = commit(&project.root, path);
        git(&project.root, &["reset", "-q", "--hard", &base]);
        let found = changes(&project.root, &head, &base).expect("the changes are read without the commit being checked out");
        assert_eq!((found.changed.iter().map(String::as_str).collect::<Vec<_>>(), found.everything.as_deref()), (components.to_vec(), everything), "{path}");
        assert_eq!(git(&project.root, &["status", "--porcelain", "--", path]), "", "{path}");
    }
}

// spec: merge-queue/queue/dependent-component-in-acceptance-order
// spec: merge-queue/queue/what-pull-request-7-and-main-change-decides-whether-it-is-brought-up-to-date
#[test]
fn only_a_component_with_a_judgment_on_another_rests_on_it() {
    let project = Project::new();
    let invoices = |parent: &str| format!("Feature: Invoices\n\n{parent}");
    let plain = invoices("  @unit\n  Scenario: Totals add up\n    When the invoice is totalled\n    Then the lines add up\n");
    let parent = invoices("  Rule: Totals\n\n    @unit\n    Scenario: Lines add up\n      When the invoice is totalled\n      Then the lines add up\n");
    write(&project.root, "specs/invoices/invoices.toml", "depends = [\"billing\"]\n");
    for (feature, rests) in [(plain, vec![]), (parent, vec!["billing".to_owned()])] {
        write(&project.root, "specs/invoices/invoices.feature", &feature);
        let head = commit(&project.root, "Invoices");
        let found = changes(&project.root, &head, &head).expect("the changes are read");
        assert_eq!(found.rests.get("invoices").into_iter().flatten().cloned().collect::<Vec<_>>(), rests);
    }
}

/// The branch, commit, files and worktrees of the repository at `root`.
fn as_it_is(root: &Path) -> ([String; 4], Vec<(String, Vec<u8>)>) {
    let mut files = vec![];
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != ".git") { folders.push(path); }
            } else {
                files.push((path.display().to_string(), std::fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    let said = [&["symbolic-ref", "HEAD"][..], &["rev-parse", "HEAD"], &["status", "--porcelain"], &["worktree", "list", "--porcelain"]];
    (said.map(|args| git(root, args)), files)
}

// spec: merge-queue/boundary/reading-a-commit-writes-nothing-in-the-project
#[test]
fn reading_what_a_commit_changes_leaves_the_projects_repository_as_it_was() {
    use alondra_engine_ports::spec_worktrees::SpecWorktrees as _;
    let project = Project::new();
    let repository = project.dir.join("repo");
    git(&project.root, &["checkout", "-q", "-b", "refunds"]);
    write(&project.root, "src/refund.rs", &format!("// {}billing\nfn refund_in_part() {{}}\n", "implements: "));
    write(&project.root, "README.md", "Refunds in part\n");
    let head = commit(&project.root, "Refund in part");
    write(&repository, "state/rates.txt", "3.0\n");
    write(&repository, "notes.txt", "not followed\n");
    let before = as_it_is(&repository);
    assert_eq!(before.0[0], "refs/heads/main");
    assert!(before.0[2].contains("state/rates.txt") && before.0[2].contains("?? notes.txt"), "{}", before.0[2]);

    let files = crate::spec_worktree::GitSpecWorktrees.changed(&repository, "main", &head).expect("the files are read");
    let found = changes(&repository, &head, "main").expect("the changes are read");

    assert_eq!(files, ["README.md", "src/refund.rs"]);
    assert_eq!(found.changed.iter().map(String::as_str).collect::<Vec<_>>(), ["billing"]);
    assert_eq!(as_it_is(&repository), before);
}
