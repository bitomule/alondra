use super::*;
use crate::probata_reading::tests::{commit, git, write, Project};
use alondra_engine_ports::probata_reading::ProbataReading;
use probata::{ledger, verify, Source};

const ORDERS: &str = "@spec:orders.checkout\nFeature: Checkout\n  An order is paid and sent.\n\n  @unit\n  Scenario: Paid and sent\n    When an order is checked out\n    Then it is paid and sent\n";
const SHIPPING: &str = "Feature: Shipping\n\n  @unit\n  Scenario: Label carries the address\n    When the label is printed\n    Then it carries the address\n";

fn code(component: &str, body: &str) -> String {
    format!("// {}{component}\nfn {body}() {{}}\n", "implements: ")
}

/// Judges the composition of "orders/checkout" met and records that every test passes, as the
/// worktree of the project is.
fn validate(project: &Project) {
    let root = &project.root;
    let workspace = probata::read(&Source::Folder, &[root.join("specs")], root).unwrap();
    assert_eq!(workspace.errors().map(|error| error.message.clone()).collect::<Vec<_>>(), Vec::<String>::new());
    let store = ledger::store::open(root).unwrap();
    for check in workspace.checks(root).unwrap().iter().filter(|check| check.kind == "test") {
        let component = check.subject.split('/').next().unwrap();
        ledger::lines::add(&store, component, check.fingerprint.as_deref().unwrap(), None).unwrap();
    }
    store.save().unwrap();
    ledger::store::close(root);
    workspace.judge(root, &verify::JudgeArgs {
        reference: "orders/checkout".into(), kind: "composition".into(), verdict: "met".into(), reasoning: "Paying and sending is all of it.".into(),
        nearest_wrong: Some("An order that is paid and never sent.".into()), by: Some("agent".into()), ..Default::default()
    }).unwrap();
    ledger::store::close(root);
}

fn owed(project: &Project, commit: &str) -> Vec<String> {
    git(&project.root, &["reset", "-q", "--hard", commit]);
    let reading: std::sync::Arc<ProbataReading> = crate::probata_reading::read(&project.root, commit, None).expect("the commit is read");
    reading.owed().into_iter().map(|item| item.subject).collect()
}

/// A project where "orders" depends on "billing" and "shipping", and a commit that changes each of
/// those two alone, every check valid at both.
struct TwoSides {
    project: Project,
    billing: String,
    shipping: String,
}

impl TwoSides {
    fn new(also: impl Fn(&str) -> Option<String>) -> Self {
        let project = Project::new();
        let root = project.root.clone();
        let mark = |reference: &str| format!("// {}{reference}\nfn checks() {{}}\n", "spec: ");
        for (path, text) in [
            ("specs/shipping/shipping.feature", SHIPPING.to_owned()), ("specs/orders/checkout.feature", ORDERS.to_owned()),
            ("specs/orders/checkout.toml", "depends = [\"billing\", \"shipping\"]\n".to_owned()), ("src/label.rs", code("shipping", "label")),
            ("tests/label_test.rs", mark("shipping/label-carries-the-address")), ("tests/checkout_test.rs", mark("orders/checkout/paid-and-sent")),
        ] {
            write(&root, path, &text);
        }
        let base = commit(&root, "Three components");
        validate(&project);
        let side = |path: &str, component: &str, body: &str| {
            git(&root, &["reset", "-q", "--hard", &base]);
            write(&root, path, &code(component, body));
            if let Some(text) = also(component) {
                write(&root, "README.md", &text);
            }
            let head = commit(&root, component);
            validate(&project);
            assert_eq!(owed(&project, &head), Vec::<String>::new(), "{component} alone has everything valid");
            head
        };
        let (billing, shipping) = (side("src/refund.rs", "billing", "refund_in_part"), side("src/label.rs", "shipping", "label_in_colour"));
        git(&root, &["reset", "-q", "--hard", &base]);
        Self { project, billing, shipping }
    }

    /// Every reference but the ledger, the worktrees, what is not committed and the commit checked out.
    fn as_it_is(&self) -> [String; 4] {
        [&["for-each-ref", "--exclude=refs/probata/"][..], &["worktree", "list", "--porcelain"], &["status", "--porcelain"], &["rev-parse", "HEAD"]]
            .map(|args| git(&self.project.root, args))
    }
}

// spec: merge-queue/queue/what-a-merge-would-leave-to-validate-is-read-without-running-a-test-or-checking-anything-out
#[test]
fn two_changes_that_are_valid_apart_leave_what_a_third_component_rests_on() {
    let sides = TwoSides::new(|_| None);
    let root = &sides.project.root;
    write(root, "notes.txt", "not committed\n");
    let before = sides.as_it_is();

    let left = left_by_merging(root, &sides.billing, &sides.shipping);

    assert_eq!(left, Ok(vec!["orders/checkout".to_owned()]));
    assert_eq!(left_by_merging(root, &sides.shipping, &sides.billing), left, "either side can be the pull request");
    assert_eq!(sides.as_it_is(), before);
}

// spec: merge-queue/queue/what-a-merge-would-leave-to-validate-is-read-without-running-a-test-or-checking-anything-out
#[test]
fn a_merge_whose_every_check_holds_a_result_leaves_nothing() {
    let sides = TwoSides::new(|_| None);
    let root = &sides.project.root;
    git(root, &["reset", "-q", "--hard", &sides.billing]);
    git(root, &["merge", "-q", "--no-edit", &sides.shipping]);
    validate(&sides.project);
    git(root, &["reset", "-q", "--hard", &sides.billing]);

    assert_eq!(left_by_merging(root, &sides.billing, &sides.shipping), Ok(vec![]));
}

// spec: merge-queue/queue/what-a-merge-would-leave-to-validate-is-read-without-running-a-test-or-checking-anything-out
#[test]
fn a_merge_that_conflicts_cannot_be_read() {
    let sides = TwoSides::new(|component| Some(format!("Refunds and {component}\n")));
    let before = sides.as_it_is();

    let left = left_by_merging(&sides.project.root, &sides.billing, &sides.shipping);

    let Err(ProbataUnread::Failed(why)) = left else { panic!("{left:?}") };
    assert!(why.contains("README.md"), "{why}");
    assert_eq!(sides.as_it_is(), before);
}
