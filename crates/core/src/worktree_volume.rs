// implements: worktree-volume
//! The dedicated worktree volume: how to find it and how to make it the place for new worktrees.
//! `alondra doctor` and the daemon share it. Every program it runs goes through a `Runner`, so a
//! test hands it a double instead of `diskutil`.
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::options::WorktreesRoot;

pub const NAME: &str = "AlondraWorktrees";
pub const MOUNT: &str = "/Volumes/AlondraWorktrees";
pub const FOLDER: &str = "worktrees";
pub const DISKUTIL: &str = "/usr/sbin/diskutil";
pub const MDUTIL: &str = "/usr/bin/mdutil";
pub const TMUTIL: &str = "/usr/bin/tmutil";
const PLUTIL: &str = "/usr/bin/plutil";

/// A program run about the volume, always as the signed-in account. With `plist`, its property
/// list comes back as JSON.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub program: &'static str,
    pub args: Vec<String>,
    pub plist: bool,
}

impl Command {
    pub fn new(program: &'static str, args: &[&str]) -> Self {
        Self { program, args: args.iter().map(|arg| (*arg).into()).collect(), plist: false }
    }

    pub fn plist(program: &'static str, args: &[&str]) -> Self {
        Self { plist: true, ..Self::new(program, args) }
    }

    pub fn mutates(&self) -> bool {
        let first = self.args.first().map(String::as_str);
        match self.program {
            DISKUTIL => first == Some("mount") || self.args.get(1).is_some_and(|arg| arg == "addVolume"),
            MDUTIL => first == Some("-i"),
            TMUTIL => first == Some("addexclusion"),
            _ => true,
        }
    }

    pub fn is_inventory(&self) -> bool {
        self.program == DISKUTIL && self.args.first().is_some_and(|arg| arg == "apfs") && self.args.get(1).is_some_and(|arg| arg == "list")
    }

    /// The command as a person would type it.
    pub fn shown(&self) -> String {
        std::iter::once(self.program).chain(self.args.iter().map(String::as_str)).map(quoted).collect::<Vec<_>>().join(" ")
    }
}

fn quoted(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) {
        word.into()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

pub struct Output {
    pub success: bool,
    pub text: String,
}

pub trait Runner {
    fn run(&self, command: &Command) -> Result<Output, String>;
}

/// Why a command gave no answer.
#[derive(Debug)]
pub enum Failed {
    /// The program ran and failed, or could not run.
    Command(Command),
    /// It answered something other than what was expected.
    Unreadable(&'static str),
}

/// Runs the program on this Mac.
pub struct Process;

impl Runner for Process {
    fn run(&self, command: &Command) -> Result<Output, String> {
        use std::io::Write;
        use alondra_foundation::outside::Command as Spawn;
        use std::process::Stdio;
        let output = Spawn::new(command.program).args(&command.args).stdin(Stdio::null()).output().map_err(|why| why.to_string())?;
        let mut success = output.status.success();
        let mut bytes = output.stdout;
        if success && command.plist {
            let mut convert = Spawn::new(PLUTIL)
                .args(["-convert", "json", "-o", "-", "-"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|why| why.to_string())?;
            convert.stdin.take().ok_or("plutil has no input")?.write_all(&bytes).map_err(|why| why.to_string())?;
            let converted = convert.wait_with_output().map_err(|why| why.to_string())?;
            success = converted.status.success();
            bytes = converted.stdout;
        }
        Ok(Output { success, text: String::from_utf8_lossy(&bytes).into_owned() })
    }
}

pub fn run(runner: &dyn Runner, command: Command) -> Result<String, Failed> {
    match runner.run(&command) {
        Ok(output) if output.success => Ok(output.text),
        _ => Err(Failed::Command(command)),
    }
}

fn plist(runner: &dyn Runner, program: &'static str, args: &[&str]) -> Result<Value, Failed> {
    let command = Command::plist(program, args);
    let text = run(runner, command.clone())?;
    serde_json::from_str(&text).map_err(|_| Failed::Command(command))
}

fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str).filter(|text| !text.is_empty())
}

pub struct Volume {
    pub id: String,
    pub name: String,
    pub mount: Option<PathBuf>,
}

impl Volume {
    /// Whether this is the folder set up on its own volume. Any other folder is the user's: it is
    /// reported and its volume never changed.
    pub fn holds_our_folder(&self, folder: &Path) -> bool {
        self.name.eq_ignore_ascii_case(NAME)
            && match &self.mount {
                Some(mount) => mount.join(FOLDER) == folder,
                None => folder.file_name().is_some_and(|name| name == FOLDER),
            }
    }
}

pub fn volume(runner: &dyn Runner, id: &str) -> Result<Volume, Failed> {
    let info = plist(runner, DISKUTIL, &["info", "-plist", id])?;
    Ok(Volume {
        id: text(&info, "VolumeUUID").ok_or(Failed::Unreadable("diskutil: VolumeUUID"))?.into(),
        name: text(&info, "VolumeName").unwrap_or_default().into(),
        mount: text(&info, "MountPoint").map(PathBuf::from),
    })
}

/// The identity of the volume called `AlondraWorktrees`, mounted or not.
pub fn existing(runner: &dyn Runner) -> Result<Option<String>, Failed> {
    let inventory = plist(runner, DISKUTIL, &["apfs", "list", "-plist"])?;
    let containers = inventory.get("Containers").and_then(Value::as_array).ok_or(Failed::Unreadable("diskutil: Containers"))?;
    Ok(containers
        .iter()
        .filter_map(|container| container.get("Volumes").and_then(Value::as_array))
        .flatten()
        .find(|volume| text(volume, "Name").is_some_and(|name| name.eq_ignore_ascii_case(NAME)))
        .and_then(|volume| text(volume, "APFSVolumeUUID"))
        .map(str::to_owned))
}

pub fn container(runner: &dyn Runner) -> Result<String, Failed> {
    let info = plist(runner, DISKUTIL, &["info", "-plist", "/System/Volumes/Data"])?;
    Ok(text(&info, "APFSContainerReference").ok_or(Failed::Unreadable("diskutil: APFSContainerReference"))?.into())
}

pub fn creation(container: &str) -> Command {
    Command::new(DISKUTIL, &["apfs", "addVolume", container, "APFS", NAME])
}

pub fn excluded(runner: &dyn Runner, folder: &str) -> Option<bool> {
    let result = plist(runner, TMUTIL, &["isexcluded", "-X", folder]).ok()?;
    match result.as_array()?.first()?.get("IsExcluded")? {
        Value::Bool(value) => Some(*value),
        Value::Number(value) => value.as_u64().map(|n| n != 0),
        _ => None,
    }
}

/// What adopting the volume changes outside the programs it runs.
pub trait Settings {
    fn make_folder(&self, path: &Path) -> Result<(), String>;
    fn set_root(&self, root: &WorktreesRoot) -> Result<(), String>;
}

/// Why the volume could not become the place for worktrees.
#[derive(Debug)]
pub enum Blocked {
    /// This account cannot mount it: the command is for an administrator.
    Mount(Command),
    /// This account cannot write the worktree folder in it.
    Folder,
    Failed(String),
}

impl From<Failed> for Blocked {
    fn from(failed: Failed) -> Self {
        Blocked::Failed(match failed {
            Failed::Command(command) => command.shown(),
            Failed::Unreadable(what) => what.into(),
        })
    }
}

/// A step that did not work but leaves the volume usable.
#[derive(Debug, PartialEq)]
pub enum Unresolved {
    TimeMachine(Command),
    Spotlight(Command),
}

pub struct Adopted {
    pub root: WorktreesRoot,
    pub unresolved: Vec<Unresolved>,
}

/// Makes the volume `id` the place for new worktrees. Safe to repeat: it mounts, creates and
/// excludes only what is missing.
pub fn adopt(runner: &dyn Runner, settings: &dyn Settings, id: &str) -> Result<Adopted, Blocked> {
    let mut found = volume(runner, id)?;
    if found.mount.is_none() {
        let mount = Command::new(DISKUTIL, &["mount", id]);
        if run(runner, mount.clone()).is_err() {
            return Err(Blocked::Mount(mount));
        }
        found = volume(runner, id)?;
    }
    let mount = found.mount.ok_or_else(|| Blocked::Mount(Command::new(DISKUTIL, &["mount", id])))?;
    let folder = mount.join(FOLDER);
    settings.make_folder(&folder).map_err(|_| Blocked::Folder)?;
    let root = WorktreesRoot { path: folder.clone(), volume_id: found.id };
    settings.set_root(&root).map_err(Blocked::Failed)?;
    let mut unresolved = Vec::new();
    let folder = folder.to_string_lossy();
    if excluded(runner, &folder) != Some(true) {
        let exclude = Command::new(TMUTIL, &["addexclusion", &folder]);
        if run(runner, exclude.clone()).is_err() {
            unresolved.push(Unresolved::TimeMachine(exclude));
        }
    }
    let index = Command::new(MDUTIL, &["-i", "off", &mount.to_string_lossy()]);
    if run(runner, index.clone()).is_err() {
        unresolved.push(Unresolved::Spotlight(index));
    }
    Ok(Adopted { root, unresolved })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    const ID: &str = "00000000-0000-0000-0000-000000000001";

    #[derive(Default)]
    struct Fake {
        answers: BTreeMap<String, Output>,
        ran: RefCell<Vec<String>>,
    }

    impl Fake {
        fn answer(mut self, command: Command, success: bool, text: &str) -> Self {
            self.answers.insert(command.shown(), Output { success, text: text.into() });
            self
        }

        fn inventory(self, volumes: &[(&str, &str)]) -> Self {
            let volumes: Vec<Value> = volumes.iter().map(|(name, id)| serde_json::json!({"Name": name, "APFSVolumeUUID": id})).collect();
            let text = serde_json::json!({"Containers": [{"Volumes": volumes}]}).to_string();
            self.answer(Command::plist(DISKUTIL, &["apfs", "list", "-plist"]), true, &text)
        }

        fn info(self, mount: Option<&str>) -> Self {
            let text = serde_json::json!({"VolumeUUID": ID, "VolumeName": NAME, "MountPoint": mount.unwrap_or_default()}).to_string();
            self.answer(Command::plist(DISKUTIL, &["info", "-plist", ID]), true, &text)
        }
    }

    impl Runner for Fake {
        fn run(&self, command: &Command) -> Result<Output, String> {
            self.ran.borrow_mut().push(command.shown());
            let answer = self.answers.get(&command.shown()).ok_or("not answered")?;
            Ok(Output { success: answer.success, text: answer.text.clone() })
        }
    }

    struct Files(RefCell<Vec<String>>);

    impl Settings for Files {
        fn make_folder(&self, path: &Path) -> Result<(), String> {
            self.0.borrow_mut().push(format!("folder {}", path.display()));
            Ok(())
        }
        fn set_root(&self, root: &WorktreesRoot) -> Result<(), String> {
            self.0.borrow_mut().push(format!("root {}", root.path.display()));
            Ok(())
        }
    }

    #[test]
    fn existing_finds_the_volume_whatever_the_case_of_its_name() {
        let fake = Fake::default().inventory(&[("Data", "other"), ("alondraworktrees", ID)]);
        assert_eq!(existing(&fake).unwrap().as_deref(), Some(ID));
        assert_eq!(existing(&Fake::default().inventory(&[("Data", "other")])).unwrap(), None);
    }

    // spec: worktree-volume/placement/volume-is-used-without-a-setting [unit]
    #[test]
    fn adopting_a_mounted_volume_creates_the_folder_sets_it_and_leaves_time_machine_and_spotlight_done() {
        let folder = format!("{MOUNT}/{FOLDER}");
        let fake = Fake::default()
            .info(Some(MOUNT))
            .answer(Command::plist(TMUTIL, &["isexcluded", "-X", &folder]), true, r#"[{"IsExcluded": false}]"#)
            .answer(Command::new(TMUTIL, &["addexclusion", &folder]), true, "")
            .answer(Command::new(MDUTIL, &["-i", "off", MOUNT]), true, "");
        let files = Files(RefCell::default());
        let adopted = adopt(&fake, &files, ID).unwrap();
        assert_eq!(adopted.root, WorktreesRoot { path: folder.clone().into(), volume_id: ID.into() });
        assert!(adopted.unresolved.is_empty());
        assert_eq!(*files.0.borrow(), vec![format!("folder {folder}"), format!("root {folder}")]);
    }

    #[test]
    fn adopting_a_volume_this_account_cannot_mount_names_the_mount_command() {
        let fake = Fake::default().info(None).answer(Command::new(DISKUTIL, &["mount", ID]), false, "");
        let files = Files(RefCell::default());
        let Err(Blocked::Mount(command)) = adopt(&fake, &files, ID) else { panic!("expected a mount refusal") };
        assert_eq!(command, Command::new(DISKUTIL, &["mount", ID]));
        assert!(files.0.borrow().is_empty(), "nothing is written for a volume that is not mounted");
    }

    // spec: worktree-volume/placement/volume-is-used-without-a-setting [unit]
    #[test]
    fn a_failed_exclusion_or_index_is_reported_and_the_volume_is_still_adopted() {
        let folder = format!("{MOUNT}/{FOLDER}");
        let fake = Fake::default()
            .info(Some(MOUNT))
            .answer(Command::plist(TMUTIL, &["isexcluded", "-X", &folder]), true, r#"[{"IsExcluded": false}]"#)
            .answer(Command::new(TMUTIL, &["addexclusion", &folder]), false, "")
            .answer(Command::new(MDUTIL, &["-i", "off", MOUNT]), false, "");
        let adopted = adopt(&fake, &Files(RefCell::default()), ID).unwrap();
        assert_eq!(adopted.unresolved.len(), 2);
    }
}
