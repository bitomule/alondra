//! Claude Code's own record of a session: the transcript a node or the orchestrator resumes, and
//! the files of its subagents. Read, never written.
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

const WITNESS_BYTES: u64 = 8 * 1024 * 1024;

pub use alondra_core::claude_account::MissingHistory;

/// Where a session's history is looked for: the host's environment, whether its profile is an
/// account folder of Alondra's, which must link the shared sessions folder, and the folder of the
/// session's execution, which changes whenever one of its hosts starts or closes.
pub struct Profile<'a> {
    pub environment: &'a BTreeMap<String, String>,
    pub managed: bool,
    pub execution: &'a Path,
}

pub fn available(environment: &BTreeMap<String, String>, session: &str, directory: &Path) -> bool {
    transcript(environment, session, directory).is_some()
}

/// `Ok` when the profile holds a file of the session's history, which Claude resumes from whatever
/// folder it starts in, else why it does not.
pub fn diagnose(profile: &Profile<'_>, session: &str) -> Result<(), MissingHistory> {
    if kept(profile.environment, session) {
        return Ok(());
    }
    let configured = alondra_core::claude_account::configured_profile(&|key: &str| profile.environment.get(key).cloned());
    let Some(home) = profile.environment.get("HOME").map(Path::new) else { return Err(MissingHistory::ProfileFolderMissing) };
    let folder = alondra_core::claude_account::config_folder(configured.as_deref(), home);
    let Ok(meta) = std::fs::metadata(&folder) else { return Err(MissingHistory::ProfileFolderMissing) };
    if let (Ok(profile_born), Some(execution_changed)) = (meta.created(), std::fs::metadata(profile.execution).ok().and_then(|meta| meta.modified().ok()))
        && profile_born > execution_changed {
        return Err(MissingHistory::ProfileRecreated);
    }
    if profile.managed && !std::fs::symlink_metadata(folder.join("projects")).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(MissingHistory::ProfileNotShared);
    }
    Err(MissingHistory::TranscriptDeleted)
}

fn kept(environment: &BTreeMap<String, String>, session: &str) -> bool {
    let Ok(session) = alondra_foundation::MessageUuid::new(session) else { return false };
    let Some(projects) = projects(environment) else { return false };
    let Ok(buckets) = std::fs::read_dir(projects) else { return false };
    let file = format!("{}.jsonl", session.as_str());
    buckets.filter_map(Result::ok).any(|bucket| {
        bucket.file_type().is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
            && std::fs::symlink_metadata(bucket.path().join(&file)).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    })
}

/// The sessions folder of the profile `environment` starts Claude with, through the link a managed
/// account keeps to the shared one.
fn projects(environment: &BTreeMap<String, String>) -> Option<PathBuf> {
    let home = environment.get("HOME").map(Path::new).filter(|home| normal_absolute(home))?;
    let profile = alondra_core::claude_account::configured_profile(&|key: &str| environment.get(key).cloned());
    if profile.as_ref().is_some_and(|profile| !normal_absolute(profile)) { return None; }
    // Managed Claude accounts deliberately share this root through a link to the native profile.
    alondra_core::claude_account::config_folder(profile.as_deref(), home).join("projects").canonicalize().ok()
}

/// The native transcript of `session`, which Claude Code keeps in a project folder of the profile
/// `environment` selects, once a conversation record of it in `directory` proves it is that session's.
pub fn transcript(environment: &BTreeMap<String, String>, session: &str, directory: &Path) -> Option<PathBuf> {
    located(environment, session, directory).ok().flatten()
}

/// `transcript`, telling a transcript that is gone from one that could not be looked for: `Ok(None)`
/// when the profile's project folders were read and none holds a transcript of `session` recorded
/// in `directory`, or the profile has no project folder at all; an error when the session,
/// worktree or profile cannot be read, or reading a folder or a transcript failed otherwise.
pub fn located(environment: &BTreeMap<String, String>, session: &str, directory: &Path) -> std::io::Result<Option<PathBuf>> {
    use std::io::{Error, ErrorKind};
    let session = alondra_foundation::MessageUuid::new(session).map_err(|_| Error::new(ErrorKind::InvalidInput, "the session is not a Claude session id"))?;
    if !normal_absolute(directory) || !std::fs::symlink_metadata(directory).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink()) {
        return Err(Error::new(ErrorKind::InvalidInput, "the worktree is not a folder of its own"));
    }
    let home = environment.get("HOME").map(Path::new).filter(|home| normal_absolute(home))
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "the profile has no home"))?;
    let profile = alondra_core::claude_account::configured_profile(&|key: &str| environment.get(key).cloned());
    if profile.as_ref().is_some_and(|profile| !normal_absolute(profile)) {
        return Err(Error::new(ErrorKind::InvalidInput, "the profile is not an absolute folder"));
    }
    let projects = alondra_core::claude_account::config_folder(profile.as_deref(), home).join("projects");
    // Managed Claude accounts deliberately share this root through a link to the native profile.
    let projects = match projects.canonicalize() {
        Ok(projects) => projects,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let file = format!("{}.jsonl", session.as_str());
    for bucket in std::fs::read_dir(projects)? {
        let bucket = bucket?;
        if !bucket.file_type().is_ok_and(|kind| kind.is_dir() && !kind.is_symlink()) {
            continue;
        }
        let path = bucket.path().join(&file);
        if witnessed(&path, session.as_str(), directory)? {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// The transcripts of the subagents the session of `transcript` ran, which Claude Code keeps in a
/// folder named after the session, next to its transcript.
pub fn subagent_transcripts(transcript: &Path) -> Vec<PathBuf> {
    let folder = transcript.with_extension("").join("subagents");
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "jsonl"))
        .collect();
    found.sort();
    found
}

fn normal_absolute(path: &Path) -> bool {
    path.is_absolute() && path.components().all(|part| matches!(part, Component::RootDir | Component::Normal(_)))
}

/// Whether `path` is the transcript of `session` recorded in `directory`: false when there is no
/// such file or it is not that session's; an error when it is there and could not be read.
fn witnessed(path: &Path, session: &str, directory: &Path) -> std::io::Result<bool> {
    let Some(directory) = directory.to_str() else { return Ok(false) };
    let real = std::fs::canonicalize(directory).ok();
    let real = real.as_deref().and_then(Path::to_str);
    let before = match std::fs::symlink_metadata(path) {
        Ok(before) => before,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if !before.is_file() || before.file_type().is_symlink() || before.len() == 0 { return Ok(false); }
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC).open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || opened.dev() != before.dev() || opened.ino() != before.ino() { return Ok(false); }
    Ok(BufReader::new(file.take(WITNESS_BYTES)).lines().map_while(Result::ok).any(|line| {
        let Ok(record) = serde_json::from_str::<serde_json::Value>(&line) else { return false };
        let Some(kind @ ("user" | "assistant")) = record["type"].as_str() else { return false };
        record["sessionId"].as_str() == Some(session)
            && record["cwd"].as_str().is_some_and(|cwd| cwd == directory || Some(cwd) == real)
            && record["message"]["role"].as_str() == Some(kind)
            && match &record["message"]["content"] {
                serde_json::Value::String(text) => !text.trim().is_empty(),
                serde_json::Value::Array(content) => content.iter().any(|block| block["type"] == "text" && block["text"].as_str().is_some_and(|text| !text.trim().is_empty())),
                _ => false,
            }
    }))
}

#[cfg(all(test, not(feature = "whole-engine")))]
mod tests {
    use super::*;
    use crate::test_support::Directory;

    const SESSION: &str = "00000000-0000-4000-8000-000000000001";

    struct Fixture {
        _root: Directory,
        environment: BTreeMap<String, String>,
        directory: PathBuf,
        bucket: PathBuf,
        transcript: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = Directory::new();
            let directory = root.join("repo");
            let home = root.join("home");
            let bucket = home.join(".claude/projects/project");
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::create_dir_all(&bucket).unwrap();
            let transcript = bucket.join(format!("{SESSION}.jsonl"));
            Self { _root: root, environment: BTreeMap::from([("HOME".into(), home.display().to_string())]), directory, bucket, transcript }
        }

        fn record(&self, kind: &str) -> serde_json::Value {
            serde_json::json!({"type": kind, "sessionId": SESSION, "cwd": self.directory, "message": {"role": kind, "content": "Retained native conversation"}})
        }

        fn write(&self, record: &serde_json::Value) {
            std::fs::write(&self.transcript, format!("{record}\n")).unwrap();
        }

        fn available(&self) -> bool { available(&self.environment, SESSION, &self.directory) }
    }

    // spec: session-recovery.lost-conversation/lost-starts-new-session
    #[test]
    fn a_transcript_is_gone_only_when_the_profile_was_read_and_holds_none() {
        let f = Fixture::new();
        assert_eq!(located(&f.environment, SESSION, &f.directory).unwrap(), None, "no transcript in a profile that was read");
        f.write(&f.record("user"));
        assert_eq!(located(&f.environment, SESSION, &f.directory).unwrap(), Some(f.transcript.clone()));
        std::fs::remove_file(&f.transcript).unwrap();
        assert_eq!(located(&f.environment, SESSION, &f.directory).unwrap(), None);
        std::fs::remove_dir_all(f.bucket.parent().unwrap()).unwrap();
        assert_eq!(located(&f.environment, SESSION, &f.directory).unwrap(), None, "a profile with no project folder holds no transcript");
        assert!(located(&BTreeMap::new(), SESSION, &f.directory).is_err(), "a profile with no home cannot be read");
        assert!(located(&f.environment, "../another", &f.directory).is_err());
        assert!(located(&f.environment, SESSION, Path::new("relative/repo")).is_err());
    }

    #[test]
    fn a_transcript_that_cannot_be_read_is_not_gone() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new();
        f.write(&f.record("user"));
        std::fs::set_permissions(&f.bucket, std::fs::Permissions::from_mode(0o000)).unwrap();
        let unreadable = located(&f.environment, SESSION, &f.directory);
        std::fs::set_permissions(&f.bucket, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(unreadable.is_err(), "{unreadable:?}");
    }

    #[test]
    fn native_user_and_assistant_history_prove_the_session_in_its_original_directory() {
        let f = Fixture::new();
        for kind in ["user", "assistant"] {
            f.write(&f.record(kind));
            assert!(f.available(), "a native {kind} record proves the retained session");
        }
        let mut blocks = f.record("assistant");
        blocks["message"]["content"] = serde_json::json!([{"type":"text", "text":"Retained assistant text"}]);
        f.write(&blocks);
        assert!(f.available());
    }

    #[test]
    fn a_folder_reached_through_a_link_is_the_one_claude_wrote_under_its_real_path() {
        let f = Fixture::new();
        let link = f._root.join("link");
        std::os::unix::fs::symlink(f._root.join("."), &link).unwrap();
        let through_link = link.join("repo");
        let mut real = f.record("user");
        real["cwd"] = serde_json::json!(f.directory.canonicalize().unwrap());
        f.write(&real);
        assert!(available(&f.environment, SESSION, &through_link), "Claude records the real path of the folder it ran in");
        let mut elsewhere = f.record("user");
        elsewhere["cwd"] = serde_json::json!(f._root.join("other"));
        f.write(&elsewhere);
        assert!(!available(&f.environment, SESSION, &through_link));
    }

    #[test]
    fn missing_empty_or_non_conversation_files_do_not_prove_a_session() {
        let f = Fixture::new();
        assert!(!f.available());
        for body in ["", "\n", "not json\n", "{}\n"] {
            std::fs::write(&f.transcript, body).unwrap();
            assert!(!f.available(), "{body:?}");
        }
        for record in [
            serde_json::json!({"type":"system", "sessionId": SESSION, "cwd": f.directory}),
            serde_json::json!({"type":"user", "sessionId": SESSION, "cwd": f.directory, "message":{"role":"user", "content":""}}),
            serde_json::json!({"type":"assistant", "sessionId": SESSION, "cwd": f.directory, "message":{"role":"assistant", "content":[]}}),
        ] {
            f.write(&record);
            assert!(!f.available(), "{record}");
        }
    }

    #[test]
    fn another_session_directory_role_or_file_path_is_not_a_witness() {
        let f = Fixture::new();
        for (field, value) in [("sessionId", "00000000-0000-4000-8000-000000000002"), ("cwd", "/another/repo")] {
            let mut record = f.record("user");
            record[field] = serde_json::json!(value);
            f.write(&record);
            assert!(!f.available(), "{record}");
        }
        let mut wrong_role = f.record("user");
        wrong_role["message"]["role"] = serde_json::json!("assistant");
        f.write(&wrong_role);
        assert!(!f.available());
        f.write(&f.record("user"));
        assert!(f.available());
        assert!(!available(&f.environment, "../another", &f.directory));
        assert!(!available(&f.environment, SESSION, Path::new("relative/repo")));
        assert!(!available(&BTreeMap::new(), SESSION, &f.directory));
        std::fs::rename(&f.transcript, f.bucket.join("another.jsonl")).unwrap();
        assert!(!f.available());
        let nested = f.bucket.join("nested");
        std::fs::create_dir(&nested).unwrap();
        std::fs::rename(f.bucket.join("another.jsonl"), nested.join(format!("{SESSION}.jsonl"))).unwrap();
        assert!(!f.available(), "only immediate project buckets can hold the native session");
    }

    #[test]
    fn transcript_or_project_bucket_links_are_not_native_history_witnesses() {
        let f = Fixture::new();
        f.write(&f.record("user"));
        let retained = f.bucket.join("retained.jsonl");
        std::fs::rename(&f.transcript, &retained).unwrap();
        std::os::unix::fs::symlink(&retained, &f.transcript).unwrap();
        assert!(!f.available());
        std::fs::remove_file(&f.transcript).unwrap();
        std::fs::rename(&retained, &f.transcript).unwrap();
        let outside = f._root.join("outside-projects");
        std::fs::rename(&f.bucket, &outside).unwrap();
        std::os::unix::fs::symlink(outside, &f.bucket).unwrap();
        assert!(!f.available());
    }

    fn diagnosed(f: &Fixture, managed: bool, execution: &Path) -> Result<(), MissingHistory> {
        diagnose(&Profile { environment: &f.environment, managed, execution }, SESSION)
    }

    #[test]
    fn a_kept_session_file_resumes_from_any_folder_and_a_missing_one_says_why() {
        let mut f = Fixture::new();
        let execution = f._root.join("execution");
        std::fs::create_dir(&execution).unwrap();
        let mut elsewhere = f.record("user");
        elsewhere["cwd"] = serde_json::json!("/Users/ana/elsewhere");
        f.write(&elsewhere);
        assert_eq!(diagnosed(&f, false, &execution), Ok(()), "Claude resumes a kept session whatever folder it starts in");
        std::fs::remove_file(&f.transcript).unwrap();
        assert_eq!(diagnosed(&f, false, &execution), Err(MissingHistory::TranscriptDeleted));

        let managed = f._root.join("managed-profile");
        f.environment.insert("CLAUDE_CONFIG_DIR".into(), managed.display().to_string());
        assert_eq!(diagnosed(&f, true, &execution), Err(MissingHistory::ProfileFolderMissing));
        std::fs::create_dir_all(managed.join("projects")).unwrap();
        assert_eq!(diagnosed(&f, true, &execution), Err(MissingHistory::ProfileRecreated), "created after the execution last changed");
        let later = f._root.join("later-execution");
        std::fs::create_dir(&later).unwrap();
        std::fs::write(later.join("host.lock"), "").unwrap();
        assert_eq!(diagnosed(&f, true, &later), Err(MissingHistory::ProfileNotShared), "its own sessions folder");
        std::fs::remove_dir(managed.join("projects")).unwrap();
        std::os::unix::fs::symlink(f.bucket.parent().unwrap(), managed.join("projects")).unwrap();
        assert_eq!(diagnosed(&f, true, &later), Err(MissingHistory::TranscriptDeleted));
        f.write(&f.record("assistant"));
        assert_eq!(diagnosed(&f, true, &later), Ok(()));
    }

    #[test]
    fn the_selected_profile_and_its_shared_projects_root_supply_the_native_history() {
        let mut f = Fixture::new();
        f.write(&f.record("user"));
        let managed = f._root.join("managed-profile");
        std::fs::create_dir(&managed).unwrap();
        f.environment.insert("CLAUDE_CONFIG_DIR".into(), managed.display().to_string());
        assert!(!f.available(), "history from another profile cannot stand in for the selected one");
        std::os::unix::fs::symlink(f.bucket.parent().unwrap(), managed.join("projects")).unwrap();
        assert!(f.available(), "managed accounts share the native profile's projects root deliberately");
        f.environment.remove("CLAUDE_CONFIG_DIR");
        f.environment.insert("CLAUDE_HOME".into(), managed.display().to_string());
        assert!(f.available());
    }
}
