use super::*;
use crate::probata_reading::tests::{commit, git, write, Project};
use alondra_engine_ports::probata_reading::ProbataReading;
use probata::{ledger, Source};

const ORDERS: &str = "@spec:orders.checkout\nFeature: Checkout\n  An order is paid and sent.\n\n  @unit\n  Scenario: Paid and sent\n    When an order is checked out\n    Then it is paid and sent\n";
const SHIPPING: &str = "Feature: Shipping\n\n  @unit\n  Scenario: Label carries the address\n    When the label is printed\n    Then it carries the address\n";
/// A runner without `inputs`: its tests are part of the complete run.
const METHODS: &str = "[runner.unit]\npath = \"tools/runner.sh\"\n";
const COMPLETE: &str = "complete";

fn code(component: &str, body: &str) -> String {
    format!("// {}{component}\nfn {body}() {{}}\n", "implements: ")
}

/// Records every run green at the content the worktree of the project has, as `alondra spec run`
/// does when every test passes.
fn validate(project: &Project) {
    let root = &project.root;
    let workspace = probata::read(&Source::Folder, &[root.join("specs")], root).unwrap();
    assert_eq!(workspace.errors().map(|error| error.message.clone()).collect::<Vec<_>>(), Vec::<String>::new());
    let store = ledger::store::open(root).unwrap();
    for run in workspace.checks(root).unwrap().iter().filter(|check| check.kind == "run") {
        let runner = (run.subject != COMPLETE).then_some(run.subject.as_str());
        ledger::runs::add(&store, runner, run.fingerprint.as_deref().unwrap()).unwrap();
    }
    store.save().unwrap();
    ledger::store::close(root);
}

fn owed(project: &Project, commit: &str) -> Vec<String> {
    git(&project.root, &["reset", "-q", "--hard", commit]);
    let reading: std::sync::Arc<ProbataReading> = crate::probata_reading::read(&project.root, commit, None).expect("the commit is read");
    reading.owed().into_iter().map(|item| item.subject).collect()
}

/// One side of the merge: the file it writes, the component that file implements and its function.
type Side = (&'static str, &'static str, &'static str);

/// A project with "billing", "shipping" and "orders", and two commits from one base, `ours` and
/// `theirs`, each green alone.
struct TwoSides {
    project: Project,
    ours: String,
    theirs: String,
}

impl TwoSides {
    /// `billing` changes "billing" and `shipping` changes "shipping": the two never cross.
    fn apart(also: impl Fn(&str) -> Option<String>) -> Self {
        Self::new([("src/refund.rs", "billing", "refund_in_part"), ("src/label.rs", "shipping", "label_in_colour")], also)
    }

    /// Both change files of "orders".
    fn crossing() -> Self {
        Self::new([("src/pay.rs", "orders", "pay_by_card"), ("src/send.rs", "orders", "send_by_post")], |_| None)
    }

    fn new(sides: [Side; 2], also: impl Fn(&str) -> Option<String>) -> Self {
        let project = Project::new();
        let root = project.root.clone();
        let mark = |reference: &str| format!("// {}{reference}\nfn checks() {{}}\n", "spec: ");
        for (path, text) in [
            ("specs/probata.toml", METHODS.to_owned()),
            ("specs/shipping/shipping.feature", SHIPPING.to_owned()), ("specs/orders/checkout.feature", ORDERS.to_owned()),
            ("specs/orders/checkout.toml", "depends = [\"billing\", \"shipping\"]\n".to_owned()), ("src/label.rs", code("shipping", "label")),
            ("src/order.rs", code("orders", "order")),
            ("tests/label_test.rs", mark("shipping/label-carries-the-address")), ("tests/checkout_test.rs", mark("orders/checkout/paid-and-sent")),
        ] {
            write(&root, path, &text);
        }
        let base = commit(&root, "Three components");
        validate(&project);
        let side = |(path, component, body): Side| {
            git(&root, &["reset", "-q", "--hard", &base]);
            write(&root, path, &code(component, body));
            if let Some(text) = also(component) {
                write(&root, "README.md", &text);
            }
            let head = commit(&root, body);
            validate(&project);
            assert_eq!(owed(&project, &head), Vec::<String>::new(), "{body} alone has everything valid");
            head
        };
        let (ours, theirs) = (side(sides[0]), side(sides[1]));
        git(&root, &["reset", "-q", "--hard", &base]);
        Self { project, ours, theirs }
    }

    /// Every reference but the ledger, the worktrees, what is not committed and the commit checked out.
    fn as_it_is(&self) -> [String; 4] {
        [&["for-each-ref", "--exclude=refs/probata/"][..], &["worktree", "list", "--porcelain"], &["status", "--porcelain"], &["rev-parse", "HEAD"]]
            .map(|args| git(&self.project.root, args))
    }
}

// spec: merge-queue/queue/what-a-merge-would-leave-to-validate-is-read-without-running-a-test-or-checking-anything-out
#[test]
fn two_changes_green_apart_that_do_not_cross_leave_nothing() {
    let sides = TwoSides::apart(|_| None);
    let root = &sides.project.root;
    write(root, "notes.txt", "not committed\n");
    let before = sides.as_it_is();

    let left = left_by_merging(root, &sides.ours, &sides.theirs);

    assert_eq!(left, Ok(vec![]), "no run of the merge is asked when the sides do not cross");
    assert_eq!(left_by_merging(root, &sides.theirs, &sides.ours), left, "either side can be the pull request");
    assert_eq!(sides.as_it_is(), before);
}

// spec: merge-queue/queue/what-a-merge-would-leave-to-validate-is-read-without-running-a-test-or-checking-anything-out
#[test]
fn two_changes_of_one_component_leave_the_complete_run() {
    let sides = TwoSides::crossing();
    let root = &sides.project.root;
    let before = sides.as_it_is();

    let left = left_by_merging(root, &sides.ours, &sides.theirs);

    assert_eq!(left, Ok(vec![COMPLETE.to_owned()]));
    assert_eq!(left_by_merging(root, &sides.theirs, &sides.ours), left, "either side can be the pull request");
    assert_eq!(sides.as_it_is(), before);
}

// spec: merge-queue/queue/what-a-merge-would-leave-to-validate-is-read-without-running-a-test-or-checking-anything-out
#[test]
fn a_merge_whose_complete_run_is_green_leaves_nothing() {
    let sides = TwoSides::crossing();
    let root = &sides.project.root;
    git(root, &["reset", "-q", "--hard", &sides.ours]);
    git(root, &["merge", "-q", "--no-edit", &sides.theirs]);
    validate(&sides.project);
    git(root, &["reset", "-q", "--hard", &sides.ours]);

    assert_eq!(left_by_merging(root, &sides.ours, &sides.theirs), Ok(vec![]));
}

// spec: merge-queue/queue/what-a-merge-would-leave-to-validate-is-read-without-running-a-test-or-checking-anything-out
#[test]
fn a_merge_that_conflicts_cannot_be_read() {
    let sides = TwoSides::apart(|component| Some(format!("Refunds and {component}\n")));
    let before = sides.as_it_is();

    let left = left_by_merging(&sides.project.root, &sides.ours, &sides.theirs);

    let Err(ProbataUnread::Failed(why)) = left else { panic!("{left:?}") };
    assert!(why.contains("README.md"), "{why}");
    assert_eq!(sides.as_it_is(), before);
}
