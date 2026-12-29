use alondra_spec_engine::{Code, EvidenceKind, Evidence, Kind, Recorded, State, Verdict, evidence_kind};

use crate::support::{self, REFUNDS_PATH, Tree, in_format, padded, problem, project, state};

/// The ledger this file describes is format 2, the one a project of `format = 2` writes.
fn billing() -> Tree {
    in_format(support::billing(), 2)
}

fn rich() -> Tree {
    in_format(support::rich(), 2)
}

const FULL: &str = "billing.refunds/full";
const FULL_ENTRY: &str = "specs/ledger/billing/scenarios/billing.refunds/full.toml";
const SUITE_ENTRY: &str = "specs/ledger/billing/suites/unit.toml";
const OVERVIEW_ENTRY: &str = "specs/ledger/reference/billing.overview.toml";
const SOME_FINGERPRINT: &str = "sha256:5f2b9c0e7a14d3368b1e4f0a9c7d2e5b8a3f6c1d0e9b8a7f6e5d4c3b2a190807";
const SHA256_OF_ABC: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn tagged(tags: &str) -> Tree {
    let mut tree = billing();
    tree.edit(REFUNDS_PATH, "@id:full\n", &format!("@id:full {tags}\n"));
    tree
}

fn evidence(name: &str, bytes: &[u8]) -> Evidence {
    Evidence { name: name.to_string(), bytes: bytes.to_vec() }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn fingerprint(value: &str) -> String {
    format!("sha256:{}", value.repeat(64 / value.len()))
}

fn suite_line(fingerprints: &[&str]) -> String {
    let quoted: Vec<String> = fingerprints.iter().map(|value| format!("\"{value}\"")).collect();
    format!("inputs = [{}]\n", quoted.join(", "))
}

fn adequate_record(inputs: &str, verdict: &str) -> String {
    format!("[[adequate]]\ninputs = \"{inputs}\"\nverdict = \"{verdict}\"\n")
}

fn suite_fingerprints(loaded: &alondra_spec_engine::Project) -> Vec<String> {
    loaded.records("billing/unit", Kind::Suite).into_iter().map(|record| record.inputs).collect()
}

/// The billing project whose suite entry holds `held`, and the fingerprint the suite has now.
fn suite_recorded_at(held: &[&str]) -> (Tree, String) {
    let tree = billing();
    let current = project(&tree).fingerprint("billing/unit", Kind::Suite).unwrap();
    let held: Vec<&str> = held.iter().map(|value| if *value == "<current>" { current.as_str() } else { value }).collect();
    (tree.with(SUITE_ENTRY, &suite_line(&held)), current)
}

// spec: spec-engine-ledger/ledger/suite-entry [unit]
#[test]
fn a_passed_suite_is_one_line_with_its_fingerprint() {
    let loaded = project(&billing());
    let inputs = loaded.fingerprint("billing/unit", Kind::Suite).unwrap();

    let entry = loaded.suite_passed("billing", "unit").unwrap();

    assert_eq!(entry.path, SUITE_ENTRY);
    assert_eq!(text(&entry.bytes), format!("inputs = [\"{inputs}\"]\n"));
}

// spec: spec-engine-ledger/ledger/suite-entry-keeps-earlier-fingerprints [unit]
#[test]
fn a_suite_recorded_at_a_new_fingerprint_keeps_the_earlier_ones_after_it() {
    let (a, b) = (fingerprint("a"), fingerprint("b"));
    let tree = billing().with(SUITE_ENTRY, &suite_line(&[&b, &a]));
    let loaded = project(&tree);
    let c = loaded.fingerprint("billing/unit", Kind::Suite).unwrap();

    let entry = loaded.suite_passed("billing", "unit").unwrap();

    assert_eq!(text(&entry.bytes), suite_line(&[&c, &b, &a]));
}

// spec: spec-engine-ledger/ledger/same-fingerprint-moves-first [unit]
#[test]
fn recording_a_fingerprint_the_entry_holds_moves_it_first_without_repeating_it() {
    let (tree, a) = suite_recorded_at(&[&fingerprint("b"), "<current>"]);

    let entry = project(&tree).suite_passed("billing", "unit").unwrap();

    assert_eq!(text(&entry.bytes), suite_line(&[&a, &fingerprint("b")]));
}

// spec: spec-engine-ledger/ledger/ninth-fingerprint-drops-the-oldest [unit]
#[test]
fn an_entry_keeps_the_8_newest_fingerprints() {
    let held: Vec<String> = ["8", "7", "6", "5", "4", "3", "2", "a"].iter().map(|value| fingerprint(value)).collect();
    let tree = billing().with(SUITE_ENTRY, &suite_line(&held.iter().map(String::as_str).collect::<Vec<_>>()));
    let loaded = project(&tree);
    let ninth = loaded.fingerprint("billing/unit", Kind::Suite).unwrap();
    let mut recorded = tree.clone();

    recorded.apply(&loaded.suite_passed("billing", "unit").unwrap());

    let kept = suite_fingerprints(&project(&recorded));
    assert_eq!(kept.len(), 8);
    assert_eq!(kept[0], ninth);
    assert!(!kept.contains(&fingerprint("a")), "{kept:?}");
    assert_eq!(kept[1..], held[..7]);
}

// spec: spec-engine-ledger/ledger/scenario-entry [unit]
#[test]
fn an_adequacy_verdict_is_the_adequate_table() {
    let loaded = project(&billing());
    let inputs = loaded.fingerprint(FULL, Kind::Adequate).unwrap();

    let entry = loaded.verdict(FULL, Kind::Adequate, Verdict::Met, &[]).unwrap();

    assert_eq!(entry.path, FULL_ENTRY);
    assert_eq!(text(&entry.bytes), format!("[[adequate]]\ninputs = \"{inputs}\"\nverdict = \"met\"\n"));
}

// spec: spec-engine-ledger/ledger/verdict-belongs-to-its-fingerprint [unit]
#[test]
fn a_new_verdict_at_a_new_fingerprint_goes_first_and_keeps_the_earlier_verdicts() {
    let a = fingerprint("a");
    let tree = billing().with(FULL_ENTRY, &adequate_record(&a, "met"));
    let loaded = project(&tree);
    let b = loaded.fingerprint(FULL, Kind::Adequate).unwrap();

    let entry = loaded.verdict(FULL, Kind::Adequate, Verdict::Unmet, &[]).unwrap();

    assert_eq!(text(&entry.bytes), format!("{}\n{}", adequate_record(&b, "unmet"), adequate_record(&a, "met")));
    let mut recorded = tree.clone();
    recorded.apply(&entry);
    assert_eq!(
        project(&recorded).records(FULL, Kind::Adequate),
        [
            Recorded { inputs: b, verdict: Some(Verdict::Unmet), evidence: Vec::new() },
            Recorded { inputs: a, verdict: Some(Verdict::Met), evidence: Vec::new() },
        ]
    );
}

// spec: spec-engine-ledger/ledger/second-verdict-keeps-the-first [unit]
#[test]
fn a_judgment_keeps_the_adequacy_already_recorded() {
    let earlier = fingerprint("e");
    let mut tree = tagged("@judged:capture").with(FULL_ENTRY, &adequate_record(&earlier, "unmet"));
    let first = project(&tree);
    let adequate = first.fingerprint(FULL, Kind::Adequate).unwrap();
    tree.apply(&first.verdict(FULL, Kind::Adequate, Verdict::Met, &[]).unwrap());

    let loaded = project(&tree);
    let judged = loaded.fingerprint(FULL, Kind::Judged).unwrap();
    let entry = loaded.verdict(FULL, Kind::Judged, Verdict::Met, &[evidence("refund.png", b"abc")]).unwrap();

    assert_eq!(entry.path, FULL_ENTRY);
    assert_eq!(
        text(&entry.bytes),
        format!(
            "{}\n{}\n[[judged]]\ninputs = \"{judged}\"\nverdict = \"met\"\nevidence = [\"{SHA256_OF_ABC}\"]\n",
            adequate_record(&adequate, "met"),
            adequate_record(&earlier, "unmet")
        )
    );
}

// spec: spec-engine-ledger/ledger/judgment-needs-its-evidence [unit]
#[test]
fn a_judgment_needs_the_kind_of_evidence_its_tag_names() {
    let refund_png = [evidence("refund.png", b"capture")];
    let refund_mov = [evidence("refund.mov", b"video")];
    let refund_mp4 = [evidence("refund.mp4", b"video")];
    let rows: [(&str, &[Evidence], bool); 6] = [
        ("@judged:capture", &[], false),
        ("@judged:capture", &refund_mov, false),
        ("@judged:capture", &refund_png, true),
        ("@judged:video", &refund_png, false),
        ("@judged:video", &refund_mp4, true),
        ("@judged", &[], true),
    ];
    for (tag, given, recorded) in rows {
        let answer = project(&tagged(tag)).verdict(FULL, Kind::Judged, Verdict::Met, given);
        let names: Vec<&str> = given.iter().map(|evidence| evidence.name.as_str()).collect();
        if recorded {
            assert_eq!(answer.unwrap().path, FULL_ENTRY, "{tag} with {names:?}");
        } else {
            let refused = answer.expect_err(&format!("{tag} with {names:?} was recorded"));
            assert_eq!(refused.code, Code::EvidenceRequired, "{tag} with {names:?}");
            assert_eq!(refused.code.as_str(), "evidence_required");
        }
    }
}

// spec: spec-engine-ledger/ledger/evidence-kinds-by-extension [unit]
#[test]
fn the_extension_says_whether_a_file_is_a_capture_or_a_video() {
    for (name, kind) in [
        ("a.png", EvidenceKind::Capture),
        ("a.jpg", EvidenceKind::Capture),
        ("a.jpeg", EvidenceKind::Capture),
        ("a.webp", EvidenceKind::Capture),
        ("a.mov", EvidenceKind::Video),
        ("a.mp4", EvidenceKind::Video),
        ("a.webm", EvidenceKind::Video),
        ("a.txt", EvidenceKind::None),
        ("a.PNG", EvidenceKind::None),
    ] {
        assert_eq!(evidence_kind(name), kind, "{name}");
    }
}

// spec: spec-engine-ledger/ledger/unmet-verdict-is-recorded [unit]
#[test]
fn an_unmet_verdict_is_recorded_and_reported() {
    let mut tree = billing();
    let loaded = project(&tree);
    let inputs = loaded.fingerprint(FULL, Kind::Adequate).unwrap();
    let entry = loaded.verdict(FULL, Kind::Adequate, Verdict::Unmet, &[]).unwrap();
    assert_eq!(text(&entry.bytes), format!("[[adequate]]\ninputs = \"{inputs}\"\nverdict = \"unmet\"\n"));

    tree.apply(&entry);
    let reloaded = project(&tree);

    assert_eq!(reloaded.recorded(FULL, Kind::Adequate).unwrap().verdict, Some(Verdict::Unmet));
    assert_eq!(state(&reloaded.report(None), FULL, Kind::Adequate), State::Unmet);
}

// spec: spec-engine-ledger/ledger/reference-entry [unit]
#[test]
fn a_reference_verdict_is_written_at_the_section_path() {
    let mut tree = rich();
    let loaded = project(&tree);
    let inputs = loaded.fingerprint("billing.overview", Kind::Reference).unwrap();

    let entry = loaded.verdict("billing.overview", Kind::Reference, Verdict::Met, &[]).unwrap();
    assert_eq!(entry.path, OVERVIEW_ENTRY);
    assert_eq!(text(&entry.bytes), format!("[[reference]]\ninputs = \"{inputs}\"\nverdict = \"met\"\n"));
    tree.apply(&entry);

    assert_eq!(
        project(&tree).records("billing.overview", Kind::Reference),
        [Recorded { inputs, verdict: Some(Verdict::Met), evidence: Vec::new() }]
    );
}

// spec: spec-engine-ledger/ledger/reads-entries-written-by-format-1 [unit]
#[test]
fn entries_written_by_format_1_still_read() {
    let mut tree = rich();
    tree.edit(REFUNDS_PATH, "@id:full\n", "@id:full @judged:capture\n");
    tree.put(SUITE_ENTRY, include_str!("../fixtures/ledger/format-1/suite.toml"));
    tree.put(FULL_ENTRY, include_str!("../fixtures/ledger/format-1/scenario.toml"));
    tree.put(OVERVIEW_ENTRY, include_str!("../fixtures/ledger/format-1/reference.toml"));

    let loaded = project(&tree);

    assert_eq!(
        loaded.records("billing/unit", Kind::Suite),
        [Recorded { inputs: fingerprint("0123456789abcdef"), verdict: None, evidence: Vec::new() }]
    );
    assert_eq!(
        loaded.records(FULL, Kind::Adequate),
        [Recorded { inputs: fingerprint("fedcba9876543210"), verdict: Some(Verdict::Met), evidence: Vec::new() }]
    );
    assert_eq!(
        loaded.records(FULL, Kind::Judged),
        [Recorded {
            inputs: fingerprint("00112233445566778899aabbccddeeff"),
            verdict: Some(Verdict::Unmet),
            evidence: vec![fingerprint("a1b2c3d4e5f60718"), fingerprint("9a8b7c6d5e4f3021")],
        }]
    );
    assert_eq!(
        loaded.records("billing.overview", Kind::Reference),
        [Recorded { inputs: fingerprint("13579bdf02468ace"), verdict: Some(Verdict::Met), evidence: Vec::new() }]
    );
}

// spec: spec-engine-ledger/ledger/format-1-entry-recorded-again [unit]
#[test]
fn recording_onto_a_format_1_entry_writes_the_current_format() {
    let tree = billing().with(SUITE_ENTRY, include_str!("../fixtures/ledger/format-1/suite.toml"));
    let loaded = project(&tree);
    let b = loaded.fingerprint("billing/unit", Kind::Suite).unwrap();

    let entry = loaded.suite_passed("billing", "unit").unwrap();

    assert_eq!(text(&entry.bytes), suite_line(&[&b, &fingerprint("0123456789abcdef")]));
}

// spec: spec-engine-ledger/ledger/reads-entries-written-by-format-2 [unit]
#[test]
fn entries_written_by_format_2_read_back_the_same() {
    let mut tree = rich();
    tree.edit(REFUNDS_PATH, "@id:full\n", "@id:full @judged:capture\n");
    tree.put(SUITE_ENTRY, include_str!("../fixtures/ledger/format-2/suite.toml"));
    tree.put(FULL_ENTRY, include_str!("../fixtures/ledger/format-2/scenario.toml"));
    tree.put(OVERVIEW_ENTRY, include_str!("../fixtures/ledger/format-2/reference.toml"));

    let loaded = project(&tree);

    let record = |inputs: &str, verdict: Option<Verdict>, evidence: &[&str]| Recorded {
        inputs: fingerprint(inputs),
        verdict,
        evidence: evidence.iter().map(|value| fingerprint(value)).collect(),
    };
    assert_eq!(
        loaded.records("billing/unit", Kind::Suite),
        [record("0123456789abcdef", None, &[]), record("1111222233334444", None, &[]), record("5555666677778888", None, &[])]
    );
    assert_eq!(
        loaded.records(FULL, Kind::Adequate),
        [record("fedcba9876543210", Some(Verdict::Unmet), &[]), record("0f1e2d3c4b5a6978", Some(Verdict::Met), &[])]
    );
    assert_eq!(
        loaded.records(FULL, Kind::Judged),
        [
            record("00112233445566778899aabbccddeeff", Some(Verdict::Met), &["a1b2c3d4e5f60718"]),
            record("99aabbccddeeff00", Some(Verdict::Unmet), &["9a8b7c6d5e4f3021", "1029384756afbecd"]),
        ]
    );
    assert_eq!(
        loaded.records("billing.overview", Kind::Reference),
        [record("13579bdf02468ace", Some(Verdict::Met), &[]), record("2468ace013579bdf", Some(Verdict::Unmet), &[])]
    );
}

// spec: spec-engine-ledger/ledger/valid-when-current-fingerprint-is-held [unit]
#[test]
fn an_entry_is_valid_when_it_holds_the_current_fingerprint() {
    let (a, c) = (fingerprint("a"), fingerprint("c"));
    for (held, expected) in [
        (vec!["<current>"], State::Valid),
        (vec![c.as_str(), "<current>", a.as_str()], State::Valid),
        (vec![c.as_str(), a.as_str()], State::Stale),
    ] {
        let (tree, _) = suite_recorded_at(&held);

        assert_eq!(state(&project(&tree).report(None), "billing/unit", Kind::Suite), expected, "{held:?}");
    }
}

// spec: spec-engine-ledger/ledger/verdict-at-the-current-fingerprint-decides [unit]
#[test]
fn the_verdict_recorded_at_the_current_fingerprint_decides() {
    let current = project(&billing()).fingerprint(FULL, Kind::Adequate).unwrap();
    let (a, c) = (fingerprint("a"), fingerprint("c"));
    for (records, expected) in [
        ([(&c, "unmet"), (&current, "met")], State::Valid),
        ([(&c, "met"), (&current, "unmet")], State::Unmet),
        ([(&c, "met"), (&a, "met")], State::Stale),
    ] {
        let written: Vec<String> = records.iter().map(|(inputs, verdict)| adequate_record(inputs, verdict)).collect();
        let tree = billing().with(FULL_ENTRY, &written.join("\n"));

        assert_eq!(state(&project(&tree).report(None), FULL, Kind::Adequate), expected, "{records:?}");
    }
}

// spec: spec-engine-ledger/ledger/unreadable-entry-is-a-problem [unit]
#[test]
fn a_ledger_file_the_engine_cannot_trust_is_refused() {
    for (path, bytes) in [
        (FULL_ENTRY, "[adequate\ninputs = \"\"\n".to_string()),
        (SUITE_ENTRY, format!("inputs = \"{SOME_FINGERPRINT}\"\nnote = \"looked fine\"\n")),
        (FULL_ENTRY, format!("[adequate]\ninputs = \"{SOME_FINGERPRINT}\"\nverdict = \"maybe\"\n")),
        (SUITE_ENTRY, "inputs = \"abc\"\n".to_string()),
        (SUITE_ENTRY, suite_line(&["1", "2", "3", "4", "5", "6", "7", "8", "9"].map(fingerprint).iter().map(String::as_str).collect::<Vec<_>>())),
        (FULL_ENTRY, format!("{}\n{}", adequate_record(SOME_FINGERPRINT, "met"), adequate_record(SOME_FINGERPRINT, "unmet"))),
    ] {
        let tree = billing().with(path, &bytes);

        let found = problem(&tree);

        assert_eq!(found.code, Code::InvalidLedger, "{bytes}: {found:#?}");
        assert_eq!(found.path, path, "{bytes}");
    }
}

// spec: spec-engine-ledger/ledger/judged-entry-needs-its-evidence [unit]
#[test]
fn a_judged_entry_written_without_evidence_is_refused_when_its_judgment_needs_some() {
    for (tag, refused) in [("@judged:capture", true), ("@judged:video", true), ("@judged", false)] {
        let mut tree = tagged(tag);
        let inputs = project(&tree).fingerprint(FULL, Kind::Judged).unwrap();
        tree.put(FULL_ENTRY, &format!("[judged]\ninputs = \"{inputs}\"\nverdict = \"met\"\n"));

        if refused {
            let found = problem(&tree);
            assert_eq!(found.code, Code::EvidenceRequired, "{tag}: {found:#?}");
            assert_eq!(found.path, FULL_ENTRY, "{tag}");
        } else {
            assert_eq!(state(&project(&tree).report(None), FULL, Kind::Judged), State::Valid, "{tag}");
        }
    }
}

// spec: spec-engine-ledger/ledger/oversized-entry-is-a-problem [unit]
#[test]
fn a_ledger_file_beyond_the_size_limit_is_refused() {
    let entry = format!("inputs = \"{SOME_FINGERPRINT}\"\n");
    assert!(project(&billing().with(SUITE_ENTRY, &padded(&entry, '#', 65_536))).recorded("billing/unit", Kind::Suite).is_some());

    let found = problem(&billing().with(SUITE_ENTRY, &padded(&entry, '#', 65_537)));

    assert_eq!(found.code, Code::TooLarge, "{found:#?}");
    assert_eq!(found.path, SUITE_ENTRY);
}

// spec: spec-engine-ledger/ledger/entry-of-nothing-is-ignored [unit]
#[test]
fn an_entry_of_a_scenario_that_no_longer_exists_is_listed_as_leftover() {
    let gone = "specs/ledger/billing/scenarios/billing.refunds/gone.toml";
    let tree = billing().with(gone, &format!("[adequate]\ninputs = \"{SOME_FINGERPRINT}\"\nverdict = \"met\"\n"));

    let report = project(&tree).report(None);

    assert_eq!(report.leftover, [gone]);
}

// spec: spec-engine-ledger/ledger/recording-unknown-subject-is-a-problem [unit]
#[test]
fn recording_a_verdict_for_nothing_is_refused() {
    let refused = project(&billing()).verdict("billing.refunds/gone", Kind::Adequate, Verdict::Met, &[]).unwrap_err();

    assert_eq!(refused.code, Code::UnknownSubject);
    assert_eq!(refused.code.as_str(), "unknown_subject");
}

// spec: spec-engine-ledger/ledger/judgment-of-plain-scenario-is-a-problem [unit]
#[test]
fn recording_a_judgment_for_a_scenario_that_is_not_judged_is_refused() {
    let refused = project(&billing()).verdict(FULL, Kind::Judged, Verdict::Met, &[]).unwrap_err();

    assert_eq!(refused.code, Code::NotJudged);
    assert_eq!(refused.code.as_str(), "not_judged");
}
