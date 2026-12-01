use super::tests::{FEATURE, SETTINGS, TESTS, run, started};
use super::*;
use crate::test_support::Directory;

const BOUNDARY: &str = include_str!("../../../specs/spec-reading/boundary.toml");

// spec: spec-reading.boundary/depends-only-on-the-spec-engine
#[test]
fn reading_specs_depends_only_on_the_spec_engine() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[\"spec-engine\"]"]);
}

/// A repository whose last commit changes `moves.rs` and keeps `capture.png`, a file whose
/// bytes name the repository's folder, so no other test reads the same git object, and larger
/// than any file the service keeps the bytes of, as captures are.
fn two_commits() -> (Directory, PathBuf, String, Vec<u8>) {
    let dir = Directory::new();
    std::fs::create_dir_all(&*dir).unwrap();
    let root = dir.canonicalize().unwrap();
    let capture = format!("capture of {}\n{}", root.display(), "x".repeat(2 * KEPT_FILE_BYTES)).into_bytes();
    run(&root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("capture.png"), &capture).unwrap();
    std::fs::write(root.join("moves.rs"), "pub fn moves() {}\n").unwrap();
    run(&root, &["add", "-A"]);
    run(&root, &["commit", "-q", "-m", "Base"]);
    std::fs::write(root.join("moves.rs"), "pub fn moved() {}\n").unwrap();
    run(&root, &["commit", "-q", "-a", "-m", "Work"]);
    let head = GitSpecWorktrees.head_commit(&root).unwrap();
    (dir, root, head, capture)
}

// spec: spec-reading.hashes/hash-is-the-files-sha256
#[test]
fn the_hash_of_a_file_is_the_sha256_of_the_bytes_the_commit_holds() {
    let (_dir, root, head, capture) = two_commits();
    let work = Commit::of(&root, &head).unwrap();
    let hash = work.digest("capture.png").expect("the commit holds the file");
    assert_eq!(format!("sha256:{hash}"), specs::fingerprint_of(Some(&capture)));
    assert_eq!(work.digest("missing.png"), None, "a path the commit does not hold");
}

// spec: spec-reading.hashes/hashed-bytes-are-not-kept
#[test]
fn hashing_a_file_keeps_none_of_its_bytes() {
    let (_dir, root, head, _) = two_commits();
    let object = String::from_utf8(git(&root, &["rev-parse", &format!("{head}:capture.png")]).unwrap()).unwrap().trim().to_owned();
    let work = Commit::of(&root, &head).unwrap();
    work.digest("capture.png").unwrap();
    assert!(work.read.lock().unwrap().files.is_empty(), "the commit keeps no bytes it only hashed");
    assert_eq!(kept(&object), None, "the service keeps no bytes it only hashed");
}

// spec: spec-reading.hashes/an-object-is-hashed-once
#[test]
fn the_same_file_hashed_for_the_base_is_not_asked_of_git_again() {
    let (_dir, root, head, capture) = two_commits();
    let work = Commit::of(&root, &head).unwrap();
    let base = Commit::of(&root, &format!("{head}~1")).unwrap();
    let hash = work.digest("capture.png").unwrap();
    let before = started();
    assert_eq!(base.digest("capture.png"), Some(hash), "the base holds the same file");
    assert_eq!(started() - before, 0, "no git was started for a file already hashed");
    assert_eq!(base.read("capture.png"), Some(capture), "its bytes are still read from git");
}

/// The files of a commit as its bytes alone: the engine hashes each file it fingerprints.
struct BytesOnly(Commit);

impl Files for BytesOnly {
    fn paths(&self) -> Vec<String> {
        self.0.paths()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.read(path)
    }
}

// spec: spec-reading.hashes/hashes-change-no-fingerprint
#[test]
fn hashing_through_the_service_changes_no_fingerprint() {
    let dir = Directory::new();
    std::fs::create_dir_all(&*dir).unwrap();
    let root = dir.canonicalize().unwrap();
    let boundary = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/billing/tests/*.rs\"]\n";
    let write = |path: &str, bytes: &[u8]| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    run(&root, &["init", "-q", "-b", "main"]);
    write("alondra.toml", SETTINGS.as_bytes());
    write("specs/billing/boundary.toml", boundary.as_bytes());
    write("specs/billing/partial.feature", FEATURE.as_bytes());
    write("crates/billing/tests/refunds.rs", TESTS.as_bytes());
    write("crates/billing/src/lib.rs", b"pub fn refund() {}\n");
    write("crates/billing/src/empty.rs", b"");
    write("crates/billing/src/binary.bin", &[0, 159, 146, 150, b'\n', 0, b'\n']);
    run(&root, &["add", "-A"]);
    run(&root, &["commit", "-q", "-m", "Start"]);
    let head = GitSpecWorktrees.head_commit(&root).unwrap();
    let fingerprints = |files: &dyn Files| {
        let project = alondra_engine_ports::spec_reading::load(files).unwrap().expect("the project uses specs");
        project.report(None).items.iter()
            .map(|item| ((item.subject.clone(), item.kind), project.fingerprint(&item.subject, item.kind)))
            .collect::<Vec<_>>()
    };

    let hashed = fingerprints(&Commit::of(&root, &head).unwrap());
    let read = fingerprints(&BytesOnly(Commit::of(&root, &head).unwrap()));

    assert!(hashed.iter().any(|((subject, _), fingerprint)| subject == "billing/unit" && fingerprint.is_some()));
    assert_eq!(hashed, read);
}

// spec: spec-reading.hashes/proposal-over-a-commit
#[test]
fn a_proposal_over_a_commit_hashes_what_it_leaves_alone_through_the_commit() {
    let (_dir, root, head, capture) = two_commits();
    let work = Commit::of(&root, &head).unwrap();
    let changes: specs::SpecFiles = [("moves.rs".to_owned(), Some("pub fn proposed() {}\n".into())), ("gone.rs".to_owned(), None)].into_iter().collect();
    let proposal = specs::Overlay { base: &work, changes: &changes, images: &specs::NoImages };

    assert_eq!(proposal.digest("capture.png").map(|hash| format!("sha256:{hash}")), Some(specs::fingerprint_of(Some(&capture))));
    assert!(work.read.lock().unwrap().files.is_empty(), "the commit keeps no bytes of the file the proposal leaves alone");
    assert_eq!(proposal.digest("moves.rs").map(|hash| format!("sha256:{hash}")), Some(specs::fingerprint_of(Some(b"pub fn proposed() {}\n"))));
    assert_eq!(proposal.digest("gone.rs"), None, "a file the proposal removes");
}
