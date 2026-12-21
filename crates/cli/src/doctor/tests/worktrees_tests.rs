// implements: worktree-volume
use super::*;
use alondra_core::options::{OptionsFile, WorktreesRoot};
use worktrees::{Command, Output};

const MOUNT: &str = "/Volumes/AlondraWorktrees";
const ROOT: &str = "/Volumes/AlondraWorktrees/worktrees";
const UUID: &str = "00000000-0000-0000-0000-000000000001";
const DISK: &str = "/usr/sbin/diskutil";
const MD: &str = "/usr/bin/mdutil";
const TM: &str = "/usr/bin/tmutil";

fn reply(sys: &Fake, request: Command, success: bool, text: &str) {
    sys.worktree_replies.borrow_mut().push_back((request, Output { success, text: text.into() }));
}

fn ran(sys: &Fake, program: &'static str, args: &[&str], success: bool) {
    reply(sys, Command::new(program, args), success, "");
}

fn read(sys: &Fake, program: &'static str, args: &[&str], value: Value) {
    reply(sys, Command::plist(program, args), true, &value.to_string());
}

fn info(sys: &Fake, mount: &str) {
    read(sys, DISK, &["info", "-plist", UUID], json!({"VolumeUUID":UUID,"MountPoint":mount,"VolumeName":"AlondraWorktrees"}));
}

fn inventory(sys: &Fake, present: bool) {
    let volumes = if present { json!([{"Name":"AlondraWorktrees","APFSVolumeUUID":UUID}]) } else { json!([]) };
    read(sys, DISK, &["apfs", "list", "-plist"], json!({"Containers":[{"Volumes":volumes}]}));
}

fn container(sys: &Fake) {
    read(sys, DISK, &["info", "-plist", "/System/Volumes/Data"], json!({"APFSContainerReference":"disk3"}));
}

fn creation(sys: &Fake, success: bool) {
    ran(sys, DISK, &["apfs", "addVolume", "disk3", "APFS", "AlondraWorktrees"], success);
}

fn exclusion(sys: &Fake, excluded: bool) {
    read(sys, TM, &["isexcluded", "-X", ROOT], json!([{"Path":ROOT,"IsExcluded":u8::from(excluded)}]));
}

fn protection(sys: &Fake) {
    exclusion(sys, false);
    ran(sys, TM, &["addexclusion", ROOT], true);
    ran(sys, MD, &["-i", "off", MOUNT], true);
}

fn checked(sys: &Fake, excluded: bool, spotlight: &str) {
    info(sys, MOUNT);
    exclusion(sys, excluded);
    reply(sys, Command::new(MD, &["-s", MOUNT]), true, spotlight);
}

fn unconfigured() -> Fake {
    let sys = Fake::healthy();
    sys.memory.borrow_mut().worktrees_on_system_disk = false;
    sys
}

fn configured() -> Fake {
    let sys = unconfigured();
    sys.set_worktrees(&WorktreesRoot { path: ROOT.into(), volume_id: UUID.into() }).unwrap();
    sys
}

fn environment(sys: &Fake) -> Env<'_> {
    Env { select: Selection::Only(vec!["worktrees".into()]), ..env(sys) }
}

fn saved(sys: &Fake) -> Option<WorktreesRoot> {
    OptionsFile::parse(sys.options_text().as_deref().unwrap_or("")).unwrap().worktrees_root
}

fn expected_root() -> Option<WorktreesRoot> {
    Some(WorktreesRoot { path: ROOT.into(), volume_id: UUID.into() })
}

fn done(sys: &Fake) {
    assert!(sys.worktree_replies.borrow().is_empty(), "expected commands were not executed");
}

fn mutated(sys: &Fake) -> bool {
    sys.worktree_calls.borrow().iter().any(Command::mutates)
}

#[test]
fn worktree_check_reports_folder_mount_backup_and_spotlight_without_changing_anything() {
    english();
    let sys = configured();
    checked(&sys, true, "/Volumes/AlondraWorktrees:\n\tIndexing disabled.");
    let outcome = diagnose(&environment(&sys)).remove(0);
    assert_eq!(outcome.status, Status::Pass);
    assert!(outcome.detail.contains(ROOT));
    assert!(outcome.detail.contains("mounted · excluded from Time Machine"));
    assert!(outcome.detail.contains("Indexing disabled."));
    assert!(!mutated(&sys));
    assert_eq!(sys.writes(), 0);
    done(&sys);
}

#[test]
fn worktree_check_warns_about_an_unmounted_volume_without_mounting_it() {
    english();
    let sys = configured();
    info(&sys, "");
    let outcome = diagnose(&environment(&sys)).remove(0);
    assert_eq!(outcome.status, Status::Warn);
    assert!(outcome.detail.contains("not mounted"));
    assert!(!mutated(&sys));
    done(&sys);
}

#[test]
fn worktree_creation_needs_no_sudo_and_excludes_only_the_folder() {
    english();
    let sys = unconfigured();
    inventory(&sys, false);
    container(&sys);
    creation(&sys, true);
    inventory(&sys, true);
    info(&sys, MOUNT);
    protection(&sys);
    let mut ui = Recorded { choices: vec![Some(0)], ..Default::default() };
    assert!(worktrees::repair(&environment(&sys), &mut ui).unwrap());
    assert_eq!(saved(&sys), expected_root());
    assert_eq!(*sys.worktree_dirs.borrow(), vec![PathBuf::from(ROOT)]);
    assert!(!ui.lines.iter().any(|line| line.contains("sudo")));
    done(&sys);
}

#[test]
fn worktree_existing_volume_is_used_without_asking_even_after_choosing_the_system_disk() {
    english();
    for chose_system_disk in [false, true] {
        let sys = unconfigured();
        sys.memory.borrow_mut().worktrees_on_system_disk = chose_system_disk;
        inventory(&sys, true);
        info(&sys, "");
        ran(&sys, DISK, &["mount", UUID], true);
        info(&sys, MOUNT);
        protection(&sys);
        let mut ui = Recorded::default();
        assert!(worktrees::repair(&environment(&sys), &mut ui).unwrap());
        assert_eq!(saved(&sys), expected_root());
        assert_eq!(*sys.worktree_dirs.borrow(), vec![PathBuf::from(ROOT)]);
        assert!(!ui.lines.iter().any(|line| line.starts_with("select ") || line.starts_with("ask ")));
        done(&sys);
    }
}

#[test]
fn worktree_check_offers_to_use_an_existing_volume() {
    english();
    let sys = unconfigured();
    sys.memory.borrow_mut().worktrees_on_system_disk = true;
    inventory(&sys, true);
    let outcome = diagnose(&environment(&sys)).remove(0);
    assert_eq!(outcome.status, Status::Warn);
    assert!(outcome.fixable());
    assert!(outcome.detail.contains("exists and is not used yet"));
    done(&sys);
}

#[test]
fn worktree_standard_account_gets_the_commands_for_an_administrator_and_is_set_up_next_time() {
    english();
    let sys = unconfigured();
    inventory(&sys, false);
    container(&sys);
    creation(&sys, false);
    inventory(&sys, false);
    let mut ui = Recorded { choices: vec![Some(0)], ..Default::default() };
    assert!(!worktrees::repair(&environment(&sys), &mut ui).unwrap());
    let text = ui.lines.join("\n");
    for command in [
        "This account cannot create the volume.",
        "sudo /usr/sbin/diskutil apfs addVolume disk3 APFS AlondraWorktrees",
        "sudo mkdir -p /Volumes/AlondraWorktrees/worktrees",
        "sudo chown ",
        "sudo /usr/bin/mdutil -i off /Volumes/AlondraWorktrees",
        "alondra doctor --fix",
    ] {
        assert!(text.contains(command), "missing {command} in {text}");
    }
    assert_eq!(saved(&sys), None);
    assert!(!sys.memory().worktrees_on_system_disk);
    done(&sys);

    inventory(&sys, true);
    info(&sys, MOUNT);
    exclusion(&sys, false);
    ran(&sys, TM, &["addexclusion", ROOT], true);
    ran(&sys, MD, &["-i", "off", MOUNT], false);
    let mut ui = Recorded::default();
    assert!(worktrees::repair(&environment(&sys), &mut ui).unwrap());
    assert_eq!(saved(&sys), expected_root());
    assert!(ui.lines.iter().any(|line| line.contains("Spotlight still indexes the volume.")));
    done(&sys);
}

#[test]
fn worktree_creation_that_leaves_the_volume_behind_still_uses_it() {
    english();
    let sys = unconfigured();
    inventory(&sys, false);
    container(&sys);
    creation(&sys, false);
    inventory(&sys, true);
    info(&sys, MOUNT);
    protection(&sys);
    let mut ui = Recorded { choices: vec![Some(0)], ..Default::default() };
    assert!(worktrees::repair(&environment(&sys), &mut ui).unwrap());
    assert_eq!(saved(&sys), expected_root());
    done(&sys);
}

#[test]
fn worktree_choice_of_the_system_disk_is_remembered() {
    english();
    let sys = unconfigured();
    let mut ui = Recorded { choices: vec![Some(1)], ..Default::default() };
    let repaired = repair(&environment(&sys), &mut ui).unwrap();
    assert_eq!(outro(&environment(&sys), &repaired), "Everything is set.");
    assert!(sys.memory().worktrees_on_system_disk);
    assert!(ui.lines.iter().any(|line| line.contains("Create a dedicated volume | Keep using the system disk")));
    let mut again = Recorded::default();
    repair(&environment(&sys), &mut again).unwrap();
    assert!(!again.lines.iter().any(|line| line.starts_with("select ")));
    assert!(!mutated(&sys));
}

#[test]
fn worktree_without_a_person_only_writes_the_commands() {
    english();
    for (yes, present) in [(false, false), (true, false), (false, true), (true, true)] {
        let sys = unconfigured();
        let before = sys.options_text();
        inventory(&sys, present);
        if !present {
            container(&sys);
        }
        let mut env = environment(&sys);
        env.yes = yes;
        let mut bytes = vec![];
        assert!(!worktrees::repair(&env, &mut Plain { out: &mut bytes }).unwrap());
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains(if present { "diskutil mount" } else { "addVolume disk3" }), "{text}");
        assert!(text.contains("tmutil addexclusion /Volumes/AlondraWorktrees/worktrees"), "{text}");
        assert!(text.contains("mdutil -i off"), "{text}");
        assert!(!mutated(&sys));
        assert_eq!(sys.options_text(), before);
        assert!(sys.worktree_dirs.borrow().is_empty());
        done(&sys);
    }
}

#[test]
fn worktree_repair_turns_spotlight_off_again_without_asking_or_sudo() {
    english();
    let sys = configured();
    checked(&sys, true, "Indexing enabled.");
    info(&sys, MOUNT);
    info(&sys, MOUNT);
    exclusion(&sys, true);
    ran(&sys, MD, &["-i", "off", MOUNT], true);
    checked(&sys, true, "Indexing disabled.");
    let mut ui = Recorded::default();
    let result = repair(&environment(&sys), &mut ui).unwrap();
    assert!(result.outcomes[0].detail.contains("Indexing disabled."));
    assert!(!ui.lines.iter().any(|line| line.starts_with("ask ") || line.starts_with("select ")));
    done(&sys);
}

#[test]
fn worktree_folder_chosen_by_the_user_is_reported_and_never_changed() {
    english();
    let sys = unconfigured();
    sys.set_worktrees(&WorktreesRoot { path: "/Volumes/Work/trees".into(), volume_id: UUID.into() }).unwrap();
    read(&sys, DISK, &["info", "-plist", UUID], json!({"VolumeUUID":UUID,"MountPoint":"/Volumes/Work","VolumeName":"Work"}));
    assert!(!worktrees::repair(&environment(&sys), &mut Recorded::default()).unwrap());
    assert!(!mutated(&sys));
    done(&sys);
}

#[test]
fn worktree_folder_that_cannot_be_written_asks_an_administrator_and_saves_nothing() {
    english();
    let sys = unconfigured();
    sys.worktree_folder_denied.set(true);
    inventory(&sys, true);
    info(&sys, MOUNT);
    let mut ui = Recorded::default();
    assert!(!worktrees::repair(&environment(&sys), &mut ui).unwrap());
    assert!(ui.lines.iter().any(|line| line.contains("sudo chown ")));
    assert_eq!(saved(&sys), None);
    done(&sys);
}

fn outside_environment(sys: &Fake) -> Env<'_> {
    Env { select: Selection::Only(vec!["worktrees.outside".into()]), ..env(sys) }
}

fn open_worktrees(sys: &Fake, tasks: Value) {
    *sys.health.borrow_mut() = Ok(json!({"version": "0.4.0", "integrity_issues": [], "open_worktrees": tasks}));
}

// spec: worktree-volume/placement/doctor-names-worktrees-outside-the-folder [unit]
#[test]
fn worktrees_outside_their_folder_fails_naming_each_open_task_that_holds_one() {
    english();
    let sys = configured();
    open_worktrees(&sys, json!([
        {"task": "t-1", "title": "Inside task", "worktrees": [format!("{ROOT}/repo/t-1")]},
        {"task": "t-2", "title": "Outside task", "worktrees": ["/work/repo/.claude/worktrees/t-2", format!("{ROOT}/repo/t-2--helper")]},
        {"task": "t-3", "title": "Helper outside", "worktrees": [format!("{ROOT}/repo/t-3"), "/work/repo/.claude/worktrees/helper"]},
    ]));
    let outcome = diagnose(&outside_environment(&sys)).remove(0);
    assert_eq!(outcome.status, Status::Fail);
    assert!(outcome.detail.contains("Outside task: /work/repo/.claude/worktrees/t-2"));
    assert!(outcome.detail.contains("Helper outside: /work/repo/.claude/worktrees/helper"));
    assert!(!outcome.detail.contains("Inside task"));
    assert!(!outcome.detail.contains("t-2--helper"));
    done(&sys);
}

// spec: worktree-volume/placement/doctor-names-worktrees-outside-the-folder [unit]
#[test]
fn worktrees_outside_their_folder_passes_when_every_open_task_is_inside() {
    english();
    let sys = configured();
    open_worktrees(&sys, json!([{"task": "t-1", "title": "Inside task", "worktrees": [format!("{ROOT}/repo/t-1")]}]));
    let outcome = diagnose(&outside_environment(&sys)).remove(0);
    assert_eq!(outcome.status, Status::Pass);
    done(&sys);
}

// spec: worktree-volume/placement/doctor-names-worktrees-outside-the-folder [unit]
#[test]
fn worktrees_outside_their_folder_says_nothing_without_a_configured_folder() {
    english();
    let sys = unconfigured();
    open_worktrees(&sys, json!([{"task": "t-1", "title": "Repository task", "worktrees": ["/work/repo/.claude/worktrees/t-1"]}]));
    assert!(diagnose(&outside_environment(&sys)).is_empty());
    done(&sys);
}

// spec: worktree-volume/placement/volume-is-used-without-a-setting [unit]
#[test]
fn worktree_check_says_the_volume_was_configured_automatically() {
    english();
    let sys = configured();
    checked(&sys, true, "/Volumes/AlondraWorktrees:\n\tIndexing disabled.");
    let outcome = diagnose(&environment(&sys)).remove(0);
    assert!(outcome.detail.contains("configured automatically"));
    done(&sys);
}

// spec: task-close/orphan-worktrees/unrecorded-worktree-kept-and-listed [unit]
#[test]
fn doctor_lists_each_worktree_no_task_recorded_with_its_path() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*home).unwrap();
    let listed = || worktrees::unrecorded_check(&alondra_core::unrecorded_worktrees::read(&home));
    assert!(listed().is_none(), "nothing listed before any sweep");
    let found = [
        std::path::PathBuf::from("/Users/ana/repo/.claude/worktrees/release-0-3-102"),
        std::path::PathBuf::from("/Volumes/AlondraWorktrees/worktrees/repo/release-0-3-102"),
    ];
    alondra_core::unrecorded_worktrees::write(&home, &found).unwrap();
    let listed = listed().unwrap();
    assert_eq!((listed.id, listed.status), ("worktrees.unrecorded", Status::Warn));
    for path in &found {
        assert!(listed.detail.contains(&path.display().to_string()), "{}", listed.detail);
    }
    assert!(checks::CHECKS.iter().any(|check| check.id == "worktrees.unrecorded"), "alondra doctor runs it");
}
