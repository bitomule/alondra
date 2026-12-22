// implements: worktree-volume
//! Makes the dedicated worktree volume the place for new worktrees when the options name no
//! folder, so Alondra never falls back to the repository on a Mac that has the volume.
use std::path::Path;

use alondra_core::options::WorktreesRoot;
use alondra_core::worktree_volume::{self as volume, Blocked, Process, Runner, Settings};
use alondra_foundation::locks::Poisonable as _;

struct Home<'a>(&'a Path);

impl Settings for Home<'_> {
    fn make_folder(&self, path: &Path) -> Result<(), String> {
        std::fs::create_dir_all(path).map_err(|why| why.to_string())
    }

    fn set_root(&self, root: &WorktreesRoot) -> Result<(), String> {
        let _writing = alondra_engine_ports::settings_file::WRITER.lock_or_recover("the settings writer");
        let text = alondra_engine_ports::options::read_options(self.0)?.unwrap_or_default();
        let updated = alondra_core::options::with_worktrees_root(&text, Some(root))?;
        alondra_engine_ports::settings_file::replace(&alondra_core::options::path_in(self.0), updated.as_bytes()).map_err(|why| why.to_string())
    }
}

pub fn adopt_on_this_mac(home: &Path) -> Result<Option<WorktreesRoot>, String> {
    if !cfg!(target_os = "macos") || std::env::var("ALONDRA_SANDBOX").as_deref() == Ok("1") {
        return Ok(None);
    }
    adopt(home, &Process)
}

pub fn adopt(home: &Path, runner: &dyn Runner) -> Result<Option<WorktreesRoot>, String> {
    let options = alondra_engine_ports::options::options_at(home).map_err(|why| why.to_string())?;
    if options.worktrees_root.is_some() {
        return Ok(options.worktrees_root);
    }
    let Some(id) = volume::existing(runner).ok().flatten() else { return Ok(None) };
    match volume::adopt(runner, &Home(home), &id) {
        Ok(adopted) => {
            for step in adopted.unresolved {
                log!("the worktree volume is set up, but not all of it: {step:?}");
            }
            log!("worktrees now go to {}, set up automatically", adopted.root.path.display());
            Ok(Some(adopted.root))
        }
        Err(Blocked::Mount(command)) => Err(format!("The worktree volume is not mounted: {}", command.shown())),
        Err(Blocked::Folder) => Err("The worktree folder could not be created in its volume".into()),
        Err(Blocked::Failed(why)) => Err(why),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use alondra_core::worktree_volume::{Command, Output};

    use super::*;

    const ID: &str = "00000000-0000-0000-0000-000000000001";

    struct Fake {
        answers: BTreeMap<String, String>,
        ran: RefCell<usize>,
    }

    impl Fake {
        fn with_volume(mount: &Path) -> Self {
            let inventory = serde_json::json!({"Containers": [{"Volumes": [{"Name": "AlondraWorktrees", "APFSVolumeUUID": ID}]}]});
            let info = serde_json::json!({"VolumeUUID": ID, "VolumeName": "AlondraWorktrees", "MountPoint": mount});
            Self::answering([
                (Command::plist(volume::DISKUTIL, &["apfs", "list", "-plist"]), inventory.to_string()),
                (Command::plist(volume::DISKUTIL, &["info", "-plist", ID]), info.to_string()),
            ])
        }

        fn without_volume() -> Self {
            let inventory = serde_json::json!({"Containers": [{"Volumes": [{"Name": "Data", "APFSVolumeUUID": "other"}]}]});
            Self::answering([(Command::plist(volume::DISKUTIL, &["apfs", "list", "-plist"]), inventory.to_string())])
        }

        fn answering(answers: impl IntoIterator<Item = (Command, String)>) -> Self {
            Self { answers: answers.into_iter().map(|(command, text)| (command.shown(), text)).collect(), ran: RefCell::new(0) }
        }
    }

    impl Runner for Fake {
        fn run(&self, command: &Command) -> Result<Output, String> {
            *self.ran.borrow_mut() += 1;
            Ok(match self.answers.get(&command.shown()) {
                Some(text) => Output { success: true, text: text.clone() },
                None => Output { success: false, text: String::new() },
            })
        }
    }

    // spec: worktree-volume/placement/volume-is-used-without-a-setting [unit]
    #[test]
    fn without_a_configured_folder_the_existing_volume_becomes_the_place_for_new_worktrees() {
        let fixture = crate::test_support::Directory::new();
        let (home, mount) = (fixture.join("home"), fixture.join("volume"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&mount).unwrap();
        let root = adopt(&home, &Fake::with_volume(&mount)).unwrap().expect("the volume is adopted");
        assert_eq!(root.path, mount.join("worktrees"));
        assert!(root.path.is_dir());
        let saved = alondra_engine_ports::options::options_at(&home).unwrap().worktrees_root;
        assert_eq!(saved, Some(root.clone()), "the setting is saved, so the next start needs no volume lookup");
        let again = Fake::without_volume();
        assert_eq!(adopt(&home, &again).unwrap(), Some(root));
        assert_eq!(*again.ran.borrow(), 0, "a configured folder is used without asking the system");
    }

    // spec: worktree-volume/placement/no-volume-keeps-the-repository [unit]
    #[test]
    fn a_mac_without_the_volume_gets_no_folder_and_keeps_its_options_untouched() {
        let fixture = crate::test_support::Directory::new();
        std::fs::create_dir_all(&fixture).unwrap();
        assert_eq!(adopt(&fixture, &Fake::without_volume()).unwrap(), None);
        assert!(!alondra_core::options::path_in(&fixture).exists());
    }
}
