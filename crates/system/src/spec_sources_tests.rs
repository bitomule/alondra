//! The files an agent names by their `source`, read from a worktree on disk.
use super::*;
use crate::test_support::Directory;
use alondra_domain_model::specs::{SpecFile, MAX_SPEC_FILE_BYTES};
use alondra_engine_ports::spec_sources::read_sources;
use std::os::unix::fs::symlink;

fn sourced(path: &str, source: &str) -> SpecFile {
    SpecFile { path: path.into(), text: None, source: Some(source.into()), mockup: None }
}

// spec: spec-proposals/specs-from-the-worktree/unreadable-source [unit]
#[test]
fn a_source_alondra_cannot_take_refuses_the_whole_call() {
    let dir = Directory::new();
    std::fs::create_dir_all(dir.join("worktree/draft/folder")).unwrap();
    std::fs::create_dir_all(dir.join("other")).unwrap();
    let root = dir.join("worktree").canonicalize().unwrap();
    std::fs::write(dir.join("other/billing.feature"), "Feature: Other\n").unwrap();
    std::fs::write(root.join("draft/billing.feature"), "Feature: Billing\n").unwrap();
    std::fs::write(root.join("draft/large.feature"), vec![b'a'; MAX_SPEC_FILE_BYTES + 1]).unwrap();
    std::fs::write(root.join("draft/binary.feature"), [0xff, 0xfe]).unwrap();
    symlink(root.join("draft/billing.feature"), root.join("draft/inside.feature")).unwrap();
    symlink(dir.join("other/billing.feature"), root.join("draft/outside.feature")).unwrap();
    symlink(dir.join("other"), root.join("draft/linked")).unwrap();
    let port = GitSpecWorktrees;
    for source in [
        "draft/none.feature", "draft/folder", "../other/billing.feature", "/etc/hosts", "draft/inside.feature",
        "draft/outside.feature", "draft/linked/billing.feature", "draft/large.feature", "draft/binary.feature",
    ] {
        let mut files = [
            sourced("specs/billing/a.feature", "draft/billing.feature"),
            sourced("specs/billing/b.feature", source),
            sourced("specs/billing/c.feature", "draft/billing.feature"),
        ];
        let refused = read_sources(Some((&port, &root)), None, &mut files).unwrap_err();
        assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some("files[1].source")), "{source}: {}", refused.message);
        assert!(refused.message.contains(source), "{}", refused.message);
    }
}
