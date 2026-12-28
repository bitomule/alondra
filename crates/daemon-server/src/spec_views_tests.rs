//! What an author reads of its draft before summarizing it, and what the daemon keeps of the summary
//! the domain cannot see: the language it declares and the images it names.
use crate::spec_checks::keep_images;
use crate::spec_views::{views, SCHEMA};
use crate::test_support::Directory;
use alondra_domain_model::spec_summary::SpecSummary;
use alondra_domain_model::specs::{Files, SpecFile};
use alondra_domain_model::{Command, SpecCheck};
use alondra_engine_ports::kept_images::HomeImages;
use alondra_view_model::Lang;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const POLLING_PATH: &str = "specs/github-reads/polling.feature";
const POLLING: &str = "@spec:github-reads.polling\nFeature: Polling\n  Polling reads the pull requests of a repository.\n\n  @id:quiet-prs\n  Scenario: Quiet pull requests\n    Given 40 pull requests with no activity\n    When Alondra reads GitHub\n    Then it makes 4 calls an hour\n";
const BILLING: &str = "@spec:billing.refunds\nFeature: Refunds\n\n  @id:full\n  Scenario: Full refund\n    Given a paid order\n    When it is refunded\n    Then the money comes back\n";

#[derive(Clone)]
struct Mem(BTreeMap<String, String>);

impl Mem {
    fn project() -> Self {
        Self(BTreeMap::from([
            ("alondra.toml".to_owned(), "format = 1\n\n[specs]\nenabled = true\n".to_owned()),
            (POLLING_PATH.to_owned(), POLLING.to_owned()),
            ("specs/billing/refunds.feature".to_owned(), BILLING.to_owned()),
        ]))
    }
}

impl Files for Mem {
    fn paths(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).map(|text| text.clone().into_bytes())
    }
}

fn draft(path: &str, text: &str) -> Vec<SpecFile> {
    vec![SpecFile::of(path.into(), Some(text.into()))]
}

fn view_of<'a>(answer: &'a Value, ends_with: &str) -> &'a Value {
    answer["views"].as_array().unwrap().iter().find(|view| view["ref"].as_str().is_some_and(|reference| reference.ends_with(ends_with)))
        .unwrap_or_else(|| panic!("no view ends with {ends_with}: {answer}"))
}

// spec: spec-summaries/spec-view/marked-views [unit]
#[test]
fn the_views_of_a_draft_come_marked_against_the_commit_without_touching_it() {
    let head = Mem::project();
    let before = head.0.clone();
    let changed = POLLING.replace("Then it makes 4 calls an hour", "Then it makes 8 calls an hour")
        + "\n  @id:new-pr\n  Scenario: A new pull request\n    Given a pull request opens\n    When Alondra reads GitHub\n    Then it shows at once\n";
    let answer = views(&head, &draft(POLLING_PATH, &changed), None, "0123456789abcdef", not_probata).unwrap();
    assert_eq!(answer["schema"], SCHEMA);
    assert_eq!(SCHEMA, "probata.views/0");
    let quiet = view_of(&answer, "quiet-prs");
    assert_eq!(quiet["change"], "changed");
    assert!(quiet["was"].to_string().contains("4 calls an hour"), "{quiet}");
    assert_eq!(view_of(&answer, "new-pr")["change"], "new");
    assert_eq!(head.0, before, "the commit's files are the same after the call");
}

// spec: spec-summaries/spec-view/narrowed [unit]
#[test]
fn a_reference_narrows_the_views_to_one_component() {
    let answer = views(&Mem::project(), &[], Some("github-reads"), "0123456789abcdef", not_probata).unwrap();
    let views = answer["views"].as_array().unwrap();
    assert!(!views.is_empty());
    assert!(views.iter().all(|view| view["component"] == "github-reads"), "{answer}");
    let everything = crate::spec_views::views(&Mem::project(), &[], None, "0123456789abcdef", not_probata).unwrap();
    assert!(everything["views"].as_array().unwrap().iter().any(|view| view["component"] == "billing"), "the unnarrowed answer holds the other component");
}

// spec: spec-summaries/spec-view/problems [unit]
#[test]
fn a_draft_the_engine_cannot_read_comes_back_as_its_problems() {
    let broken = "@spec:github-reads.polling\nFeature: Polling\n  Polling reads the pull requests of a repository.\n\n  @id:quiet-prs\n  Scenario: Quiet pull requests\n    Given 40 pull requests with no activity\n    When Alondra reads GitHub\n    Then it makes 8 calls an hour\n    And it keeps its cache warm\n    And it logs nothing\nScenari: Quiet\n";
    assert_eq!(broken.lines().count(), 12);
    assert_eq!(broken.lines().last(), Some("Scenari: Quiet"));
    let answer = views(&Mem::project(), &draft(POLLING_PATH, broken), None, "0123456789abcdef", not_probata).unwrap();
    assert_eq!(answer["views"], json!([]));
    let problems = answer["problems"].as_array().unwrap();
    assert!(
        problems.iter().any(|problem| problem["file"] == POLLING_PATH && problem["line"] == 13),
        "{answer}"
    );
}

// spec: spec-summaries/spec-view/from-the-worktree [unit]
#[test]
fn a_draft_file_with_a_text_and_a_source_is_refused_instead_of_left_out() {
    let mut files = draft(POLLING_PATH, POLLING);
    files[0].source = Some("draft/polling.feature".into());
    let refused = views(&Mem::project(), &files, Some("github-reads"), "0123456789abcdef", not_probata).unwrap_err();
    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some("files[0].source")));
}

// spec: spec-summaries/spec-view/changes-nothing [unit]
#[test]
fn reading_the_views_changes_nothing_it_is_given() {
    let head = Mem::project();
    let draft = draft(POLLING_PATH, &POLLING.replace("4 calls", "9 calls"));
    let first = views(&head, &draft, None, "0123456789abcdef", not_probata).unwrap();
    let again = views(&head, &draft, None, "0123456789abcdef", not_probata).unwrap();
    assert_eq!(first, again, "the same draft gives the same answer: nothing was left behind");
    assert_eq!(head.0, Mem::project().0);
    assert_eq!(draft[0].text.as_deref(), Some(POLLING.replace("4 calls", "9 calls").as_str()));
}

// spec: spec-summaries/spec-view/specs-off [unit]
#[test]
fn a_project_without_specs_is_refused() {
    let head = Mem(BTreeMap::from([("README.md".to_owned(), "# A project".to_owned())]));
    assert_eq!(views(&head, &[], None, "0123456789abcdef", not_probata).unwrap_err().code, "specs_off");
}

fn not_probata(_: &[(String, Option<String>)]) -> Result<Value, String> {
    panic!("these specs are not Probata's to read")
}

// spec: spec-summaries/spec-view/marked-views [unit]
#[test]
fn the_specs_of_a_probata_project_are_read_by_probata() {
    let mut head = Mem::project();
    head.0.insert("alondra.toml".to_owned(), "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\n".to_owned());
    let answer = views(&head, &draft(POLLING_PATH, POLLING), None, "0123456789abcdef", |read| Ok(json!({ "asked": read }))).unwrap();
    assert_eq!(answer["asked"], json!([[POLLING_PATH, POLLING]]));
}

fn summary(language: &str, blocks: Value) -> SpecSummary {
    serde_json::from_value(json!({ "headline": "H", "why": "W", "language": language, "blocks": blocks })).unwrap()
}

// spec: spec-summaries/summary/language [unit]
#[test]
fn a_summary_in_another_language_than_the_users_is_refused() {
    let command = Command::ProposeAmendment {
        task_id: "t".into(), amendment_id: "a1".into(), files: vec![], check: SpecCheck::default(),
        summary: Some(summary("en", json!([{ "kind": "text", "text": "x" }]))),
    };
    let refusal = crate::card_language::refusal(&command, Lang::Es).expect("the declared language is not the user's");
    assert_eq!((refusal.code.as_str(), refusal.subject.as_deref()), ("card_language_mismatch", Some("language")));
    assert!(refusal.message.contains("\"es\""), "it names the language to write in: {}", refusal.message);
    assert!(crate::card_language::refusal(&command, Lang::En).is_none());
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);
    bytes
}

fn image_block() -> Value {
    json!([{ "kind": "image", "source": "shots/after.png", "alt": "The inbox after" }])
}

// spec: spec-summaries/summary/image-kept [unit]
#[test]
fn alondra_keeps_the_image_of_an_image_block_after_the_worktree_file_is_gone() {
    let home = Directory::new();
    let images = HomeImages::new(&home);
    let mut kept = Some(summary("en", image_block()));
    let mut bytes = png(300, 200);
    bytes.resize(300 * 1024, 0);
    keep_images(kept.as_mut(), &images, &|source| match source {
        "shots/after.png" => Ok(bytes.clone()),
        other => Err(format!("{other} is gone")),
    }).unwrap();
    let kept = kept.unwrap();
    let alondra_domain_model::spec_summary::SummaryBlock::Image { image: Some(copy), .. } = &kept.blocks[0] else { panic!("{kept:?}") };
    assert_eq!((copy.width, copy.height), (300, 200));
    let drawn = kept.markdown(alondra_core::text::Lang::En);
    assert!(drawn.contains(&format!("![The inbox after]({})", copy.route())), "{drawn}");
    use alondra_domain_model::specs::KeptImages as _;
    assert_eq!(images.read(copy).map(|read| read.len()), Some(300 * 1024), "the copy Alondra kept is still there, with its digest");
}

// spec: spec-summaries/summary/limits [unit]
#[test]
fn an_image_that_is_too_large_or_neither_png_nor_jpeg_is_refused_naming_its_source() {
    let home = Directory::new();
    let images = HomeImages::new(&home);
    let mut large = png(10, 10);
    large.resize(2_097_153, 0);
    for (name, bytes) in [("2097153 bytes", large), ("not an image", b"plain text".to_vec())] {
        let mut kept = Some(summary("en", image_block()));
        let refused = keep_images(kept.as_mut(), &images, &|_| Ok(bytes.clone())).unwrap_err();
        assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("summary_invalid", Some("summary.blocks[0].source")), "{name}: {}", refused.message);
    }
}
