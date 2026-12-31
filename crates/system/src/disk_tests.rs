//! What Alondra reads of a folder's volumes, on real folders and links.
use super::*;
use crate::test_support::Directory;
use std::os::unix::fs::symlink;

fn folders(root: &Path, names: &[&str]) {
    for name in names {
        std::fs::create_dir_all(root.join(name)).unwrap();
    }
}

// spec: disk-gate/build-volume-reading/links-at-the-root-and-in-hidden-folders
#[test]
fn links_to_folders_are_found_at_the_root_and_inside_hidden_folders() {
    let root = Directory::new();
    folders(&root, &["target", ".bazel-links", "docs", ".git"]);
    std::fs::write(root.join("file"), "").unwrap();
    for link in ["output", ".bazel-links/bazel-out", "docs/linked", ".git/linked"] {
        symlink(root.join("target"), root.join(link)).unwrap();
    }
    symlink(root.join("file"), root.join("linked-file")).unwrap();
    assert_eq!(links(&root), [root.join(".bazel-links/bazel-out"), root.join("output")]);
}

// spec: disk-gate/build-volume-reading/missing-path-takes-its-nearest-folder
#[test]
fn a_path_that_does_not_exist_is_on_the_volume_of_its_nearest_folder_that_does() {
    let root = Directory::new();
    std::fs::create_dir_all(&root).unwrap();
    let there = mount(&root).expect("the folder of a test is on a volume that takes builds");
    assert_eq!(space(&there).unwrap().total, space(&root).unwrap().total, "a volume is measured where it is mounted");
    assert_eq!(mount(&root.join("out/server.pid")), Some(there), "its nearest folder is read");
    assert_eq!(mount(Path::new("relative/nowhere")), None);
}

// spec: disk-gate/build-volume-reading/broken-link-is-nothing
#[test]
fn a_link_that_leads_nowhere_is_not_followed() {
    let root = Directory::new();
    std::fs::create_dir_all(&root).unwrap();
    symlink(root.join("gone"), root.join("output")).unwrap();
    assert_eq!(links(&root), Vec::<PathBuf>::new());
}

// spec: disk-gate/build-volume-reading/only-local-writable-volumes
#[test]
fn only_a_local_writable_volume_takes_builds() {
    for (read_only, local, watched) in [(false, true, true), (true, true, false), (false, false, false)] {
        assert_eq!(takes_builds(read_only, local), watched, "read-only {read_only}, local {local}");
    }
    // The volume macOS keeps its system on is sealed read-only.
    #[cfg(target_os = "macos")]
    {
        let system = Path::new("/System/Library");
        assert!(space(system).is_some(), "it can be read");
        assert_eq!(mount(system), None, "and no build can write to it");
    }
}
