use alondra_spec_engine::{Finding, LintLimits, Rule};

use crate::support::{BOUNDARY_PATH, REFUNDS_PATH, Tree, add_component, billing, boundary_keys, line_of, project, rich};

const WIDE: LintLimits = LintLimits { owned_files: 1000, document_lines: 1000, shared_inputs: 3 };

fn lint(tree: &Tree, limits: LintLimits) -> Vec<Finding> {
    project(tree).lint(tree, &limits)
}

fn of(findings: &[Finding], rule: Rule) -> Vec<&Finding> {
    findings.iter().filter(|finding| finding.rule == rule).collect()
}

// spec: spec-engine-lint/lint/catch-all-suite [unit]
#[test]
fn a_suite_of_a_component_that_owns_more_files_than_the_limit_is_a_catch_all() {
    let tree = billing();

    let over = lint(&tree, LintLimits { owned_files: 3, ..WIDE });
    let at = lint(&tree, LintLimits { owned_files: 4, ..WIDE });

    let found = of(&over, Rule::CatchAllSuite);
    assert_eq!(found.len(), 1, "{over:#?}");
    assert_eq!((found[0].subject.as_str(), found[0].path.as_str()), ("billing/unit", BOUNDARY_PATH));
    assert_eq!(found[0].line, line_of(&tree.text(BOUNDARY_PATH), "id = \"unit\""));
    assert!(found[0].message.contains("all 4 files"), "{}", found[0].message);
    assert!(of(&at, Rule::CatchAllSuite).is_empty(), "{at:#?}");
}

// spec: spec-engine-lint/lint/shared-ownership [unit]
#[test]
fn files_two_components_own_are_reported_once_for_the_pair() {
    let mut tree = billing();
    add_component(&mut tree, "audit", "");
    let apart = lint(&tree, WIDE);
    tree.edit("specs/audit/boundary.toml", "owns = [\"crates/audit/**\"]", "owns = [\"crates/audit/**\", \"crates/billing/src/**\"]");

    let shared = lint(&tree, WIDE);

    let found = of(&shared, Rule::SharedOwnership);
    assert_eq!(found.len(), 1, "{shared:#?}");
    assert_eq!(found[0].subject, "audit, billing");
    assert!(found[0].message.contains("audit and billing own the same files (1), such as crates/billing/src/lib.rs"), "{}", found[0].message);
    assert!(of(&apart, Rule::SharedOwnership).is_empty(), "{apart:#?}");
}

const READS_WELL: &str = "
  @id:reads-well @judged
  Scenario: The receipt reads well
    Given a refunded order
    Then its receipt reads well
";

// spec: spec-engine-lint/lint/whole-component-judgment [unit]
#[test]
fn a_judgment_without_an_evidence_pattern_rests_on_its_whole_component() {
    let mut tree = rich();
    let text = tree.text(REFUNDS_PATH);
    tree.put(REFUNDS_PATH, &format!("{text}{READS_WELL}"));

    let findings = lint(&tree, WIDE);

    let found = of(&findings, Rule::WholeComponentJudgment);
    assert_eq!(found.len(), 1, "{findings:#?}");
    assert_eq!(found[0].subject, "billing.refunds/reads-well");
    assert_eq!(found[0].line, line_of(&tree.text(REFUNDS_PATH), "Scenario: The receipt reads well"));
}

fn with_document(lines: usize) -> Tree {
    let mut tree = billing().with("docs/billing.md", &"A line of prose.\n".repeat(lines));
    boundary_keys(&mut tree, "billing", "inputs = [\"docs/billing.md\"]\n");
    tree
}

// spec: spec-engine-lint/lint/whole-document [unit]
#[test]
fn a_document_longer_than_the_limit_that_a_component_rests_on_whole_is_reported() {
    let long = with_document(1001);
    let short = with_document(1000);

    let findings = lint(&long, WIDE);

    let found = of(&findings, Rule::WholeDocument);
    assert_eq!(found.len(), 1, "{findings:#?}");
    assert_eq!((found[0].subject.as_str(), found[0].path.as_str()), ("docs/billing.md", BOUNDARY_PATH));
    assert_eq!(found[0].line, line_of(&long.text(BOUNDARY_PATH), "inputs ="));
    assert!(of(&lint(&short, WIDE), Rule::WholeDocument).is_empty());
}

// spec: spec-engine-lint/lint/whole-component-dependency [unit]
#[test]
fn a_dependency_rests_on_the_whole_of_the_other_component() {
    let mut tree = billing();
    add_component(&mut tree, "accounts", "");
    let alone = lint(&tree, WIDE);
    boundary_keys(&mut tree, "billing", "depends_on = [\"accounts\"]\n");

    let findings = lint(&tree, WIDE);

    let found = of(&findings, Rule::WholeComponentDependency);
    assert_eq!(found.len(), 1, "{findings:#?}");
    assert_eq!(found[0].subject, "billing -> accounts");
    assert!(found[0].message.contains("(2 files)"), "{}", found[0].message);
    assert!(of(&alone, Rule::WholeComponentDependency).is_empty(), "{alone:#?}");
    tree.remove("crates/accounts/src/lib.rs");
    let one = lint(&tree, WIDE);
    let found = of(&one, Rule::WholeComponentDependency);
    assert!(found[0].message.contains("accounts (1 file) instead"), "{}", found[0].message);
}

// spec: spec-engine-lint/lint/undeclared-global-input [unit]
#[test]
fn a_file_that_the_limit_of_components_name_as_an_input_is_a_global_input() {
    let mut tree = billing().with("shared/settings.toml", "[shared]\n");
    boundary_keys(&mut tree, "billing", "inputs = [\"shared/settings.toml\"]\n");
    add_component(&mut tree, "accounts", "inputs = [\"shared/settings.toml\"]\n");
    let two = lint(&tree, WIDE);
    add_component(&mut tree, "money", "inputs = [\"shared/settings.toml\"]\n");

    let three = lint(&tree, WIDE);

    let found = of(&three, Rule::UndeclaredGlobalInput);
    assert_eq!(found.len(), 1, "{three:#?}");
    assert_eq!(found[0].subject, "shared/settings.toml");
    assert!(found[0].message.contains("accounts, billing, money"), "{}", found[0].message);
    assert!(of(&two, Rule::UndeclaredGlobalInput).is_empty(), "{two:#?}");
}

// spec: spec-engine-lint/lint/same-command [unit]
#[test]
fn suites_with_exactly_the_same_command_are_reported_once_for_the_group() {
    let mut tree = billing();
    add_component(&mut tree, "accounts", "");
    tree.edit("specs/accounts/boundary.toml", "//crates/accounts:test", "//shared:test");
    tree.edit(BOUNDARY_PATH, "//crates/billing:test", "//shared:test");
    let text = tree.text(BOUNDARY_PATH);
    tree.put(
        BOUNDARY_PATH,
        &format!("{text}\n[[suite]]\nid = \"contract\"\nrun = [\"bazelisk\", \"test\", \"//shared:test\", \"//billing:contract\"]\ntests = [\"crates/billing/tests/**/*.rs\"]\n"),
    );

    let findings = lint(&tree, WIDE);

    let found = of(&findings, Rule::SameCommand);
    assert_eq!(found.len(), 1, "{findings:#?}");
    assert_eq!((found[0].subject.as_str(), found[0].path.as_str()), ("accounts/unit, billing/unit", "specs/accounts/boundary.toml"));
    assert_eq!(found[0].line, line_of(&tree.text("specs/accounts/boundary.toml"), "id = \"unit\""));
    assert!(found[0].message.contains("`bazelisk test //shared:test`"), "{}", found[0].message);
    assert_eq!(found[0].rule.as_str(), "same_command");
}

// spec: spec-engine-lint/lint/line-reference [unit]
#[test]
fn a_document_a_validation_reads_must_not_cite_a_line_of_a_file() {
    let mut tree = billing();
    tree.edit(BOUNDARY_PATH, "id = \"billing\"\n", "id = \"billing\"\ninputs = [\"docs/billing.md\"]\n");
    tree.put("docs/billing.md", "# Billing\n\n\n\n\n\nSee `src/refunds.rs:42`.\n\nAnd src/refunds.rs:10-20.\nsrc/refunds.rs::refund at example.com:443\n");
    let text = tree.text(REFUNDS_PATH);
    tree.put(REFUNDS_PATH, &text.replacen("Feature:", "# src/refunds.rs:42\nFeature:", 1));
    tree.put("docs/notes.md", "src/refunds.rs:42\n");

    let findings = lint(&tree, WIDE);

    let found: Vec<(&str, usize, &str)> = of(&findings, Rule::LineReference).iter().map(|f| (f.path.as_str(), f.line, f.subject.as_str())).collect();
    assert_eq!(
        found,
        [
            ("docs/billing.md", 7, "src/refunds.rs:42"),
            ("docs/billing.md", 9, "src/refunds.rs:10-20"),
            (REFUNDS_PATH, line_of(&tree.text(REFUNDS_PATH), "# src/refunds.rs"), "src/refunds.rs:42"),
        ],
        "{findings:#?}"
    );
}
