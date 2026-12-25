//! Every copy of a program this Mac holds in the folders worth looking in: the service's PATH, the
//! terminal's and where the usual installers write. The disk is never searched through.
// implements: program-updates/copies
use std::path::{Path, PathBuf};

use crate::program_update::find_on_path;

pub trait Disk {
    /// The file `path` ends at, when it is one that can be run.
    fn file(&self, path: &Path) -> Option<PathBuf>;
    /// The version the program at `path` says it is, when it answers.
    fn version(&self, path: &Path) -> Option<String>;
}

/// Whether `path` can be run, following links to the file it ends at.
pub fn runnable(path: &Path) -> Option<PathBuf> {
    let folder = path.parent()?.to_str()?;
    let name = path.file_name()?.to_str()?;
    std::fs::canonicalize(find_on_path(folder, name)?).ok()
}

pub fn installer_folders(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".claude/local"), home.join(".local/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into()]
}

#[derive(Clone, Debug, Default)]
pub struct Places {
    pub service: String,
    pub terminal: String,
    pub installers: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramCopy {
    pub path: PathBuf,
    pub version: Option<String>,
    /// The one the terminal runs.
    pub terminal: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copies {
    /// The first on the service's PATH, which Alondra uses.
    pub used: Option<ProgramCopy>,
    pub others: Vec<ProgramCopy>,
}

fn folders(path: &str) -> impl Iterator<Item = PathBuf> {
    path.split(':').map(PathBuf::from)
}

/// Looks for `name` in `places`. Each file is named once, by the first path that reaches it, and
/// asked its version once.
pub fn find(disk: &impl Disk, name: &str, places: &Places) -> Copies {
    let at = |folder: PathBuf| {
        let path = folder.is_absolute().then(|| folder.join(name))?;
        disk.file(&path).map(|file| (path, file))
    };
    let used = folders(&places.service).find_map(at);
    let terminal = folders(&places.terminal).find_map(at).map(|(_, file)| file);
    let rest = folders(&places.service).chain(folders(&places.terminal)).chain(places.installers.iter().cloned()).filter_map(at);
    let mut seen = Vec::new();
    let mut copies = Copies::default();
    for (first, (path, file)) in used.iter().cloned().map(|found| (true, found)).chain(rest.map(|found| (false, found))) {
        if seen.contains(&file) {
            continue;
        }
        let copy = ProgramCopy { version: disk.version(&path), terminal: terminal.as_ref() == Some(&file), path };
        seen.push(file);
        if first {
            copies.used = Some(copy);
        } else {
            copies.others.push(copy);
        }
    }
    copies
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_ends_at_its_file_and_a_plain_file_is_no_program() {
        use std::os::unix::fs::PermissionsExt as _;
        let scratch = crate::test_support::Directory::new();
        scratch.create_subdirectory("");
        let (program, plain, link) = (scratch.join("program"), scratch.join("plain"), scratch.join("link"));
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::write(&plain, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink(&program, &link).unwrap();
        assert_eq!(runnable(&link), runnable(&program));
        assert!(runnable(&program).is_some());
        assert_eq!(runnable(&plain), None);
        assert_eq!(runnable(&scratch.join("absent")), None);
    }
}
