//! A Claude account is a Claude Code configuration folder (`CLAUDE_CONFIG_DIR`): its sign-in lives
//! in the Keychain under a name of that folder's own, so two folders hold two sign-ins. The default
//! account is the user's own profile, run with no `CLAUDE_CONFIG_DIR` at all, since naming even the
//! default folder selects another sign-in. Every other account's folder links what the user set up
//! in `~/.claude` (skills, agents, commands, plugins, rules, instructions, settings and the
//! conversations), so a node works the same on any account; its sign-in and `.claude.json` are its
//! own. Alondra never reads or keeps a token: `claude auth` does all of it.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use alondra_foundation::outside::Command;
use std::time::Duration;

use serde::Deserialize;

use crate::accounts::{self, AccountId};

/// What every account shares with the user's own `~/.claude`.
pub const SHARED: [&str; 8] = ["skills", "agents", "commands", "plugins", "rules", "CLAUDE.md", "settings.json", "projects"];
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(10);
/// The most of an answer Claude Code is read for.
pub const OUTPUT_LIMIT: u64 = 65536;

/// The user's own Claude Code folder, which every account links and Alondra never changes.
pub fn default_folder(user_home: &Path) -> PathBuf {
    user_home.join(".claude")
}

/// The Claude profile an environment names: `CLAUDE_CONFIG_DIR`, else `CLAUDE_HOME`; `None` is
/// Claude's own default profile. The daemon's environment names the default account's profile:
/// the one the user set Alondra up with, which nodes, setup, doctor, trust and the watcher share.
/// A folder of Alondra's accounts is never it: a node on an added account has that folder in its
/// environment, and whatever it runs must not make that account the default one too.
pub fn configured_profile(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let added = accounts::folders(&crate::config::alondra_home(env));
    ["CLAUDE_CONFIG_DIR", "CLAUDE_HOME"].into_iter().find_map(|key| env(key).filter(|value| !value.trim().is_empty())).map(PathBuf::from)
        .filter(|profile| !profile.starts_with(&added))
}

/// The `CLAUDE_CONFIG_DIR` Claude runs with for `account`: the folder Alondra keeps for an added
/// account, `default_profile` for the default one.
pub fn profile(home: &Path, account: &AccountId, default_profile: Option<&Path>) -> Option<PathBuf> {
    accounts::folder(home, account).or_else(|| default_profile.map(Path::to_path_buf))
}

/// Why the history of a Claude session is not in the profile its host starts Claude with: Claude
/// then refuses to resume it, and a new session is the only way on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingHistory {
    /// The profile's folder does not exist.
    ProfileFolderMissing,
    /// The profile's folder was created after the session's execution last changed: the one that
    /// held the session went with the folder it replaced.
    ProfileRecreated,
    /// The account's profile keeps sessions in a folder of its own instead of the shared one.
    ProfileNotShared,
    /// The profile and its link are as they should be, and the session's file is not there.
    TranscriptDeleted,
}

impl MissingHistory {
    pub fn key(self) -> &'static str {
        match self {
            Self::ProfileFolderMissing => "profile_folder_missing",
            Self::ProfileRecreated => "profile_recreated",
            Self::ProfileNotShared => "profile_not_shared",
            Self::TranscriptDeleted => "transcript_deleted",
        }
    }
}

/// `path` with its links followed, as Claude Code names it, also when its last folders are not on disk.
pub fn resolved(path: &Path) -> PathBuf {
    path.ancestors().find_map(|known| Some((known.canonicalize().ok()?, path.strip_prefix(known).ok()?)))
        .map_or_else(|| path.to_path_buf(), |(known, rest)| if rest.as_os_str().is_empty() { known } else { known.join(rest) })
}

/// The longest name Claude Code gives a project folder before it cuts it and adds a hash.
const PROJECT_NAME_LENGTH: usize = 200;

/// The name of the folder of `projects` where Claude Code keeps the sessions that run in `directory`:
/// its path with a dash for everything but ASCII letters and digits, and past 200 characters the first
/// 200 and a hash of the whole path (measured with Claude Code 2.1.354).
pub fn project_folder(directory: &Path) -> String {
    let path = directory.to_string_lossy();
    let name: String = path.encode_utf16().map(|unit| char::from_u32(unit.into()).filter(char::is_ascii_alphanumeric).unwrap_or('-')).collect();
    if name.len() <= PROJECT_NAME_LENGTH {
        return name;
    }
    let hash = path.encode_utf16().fold(0_i32, |hash, unit| hash.wrapping_shl(5).wrapping_sub(hash).wrapping_add(unit.into()));
    let (mut left, mut digits) = (hash.unsigned_abs(), vec![]);
    while left > 0 {
        digits.push(char::from_digit(left % 36, 36).expect("a digit under 36"));
        left /= 36;
    }
    if digits.is_empty() {
        digits.push('0');
    }
    format!("{}-{}", &name[..PROJECT_NAME_LENGTH], digits.iter().rev().collect::<String>())
}

/// The folder Claude keeps its jobs, sessions and plugins in for `profile`.
pub fn config_folder(profile: Option<&Path>, user_home: &Path) -> PathBuf {
    profile.map_or_else(|| default_folder(user_home), Path::to_path_buf)
}

/// The `.claude.json` Claude keeps its trust and account settings in for `profile`: inside the
/// profile's folder, or in HOME for the default one.
pub fn settings_file(profile: Option<&Path>, user_home: &Path) -> PathBuf {
    profile.unwrap_or(user_home).join(".claude.json")
}

/// When the session of the account whose [`settings_file`] holds `bytes` last worked: Claude reads
/// the user's profile with it on every sign-in, and writes there when it did.
pub fn session_worked_at(bytes: &[u8]) -> Option<crate::Millis> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Settings { oauth_account: Option<Profile> }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Profile { profile_fetched_at: Option<crate::Millis> }
    serde_json::from_slice::<Settings>(bytes).ok()?.oauth_account?.profile_fetched_at
}

/// What `claude auth status --json` says of a folder's sign-in. Never logged: it names the user.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AuthStatus {
    pub logged_in: bool,
    pub email: Option<String>,
    pub subscription: Option<String>,
    pub pay_per_use: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStatus {
    logged_in: Option<bool>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    subscription_type: Option<String>,
    #[serde(default)]
    auth_method: Option<String>,
}

/// `None` when the answer does not say: a corrupt answer, or one that claims a sign-in while the
/// command failed.
pub fn parse_status(success: bool, bytes: &[u8]) -> Option<AuthStatus> {
    if bytes.len() as u64 > OUTPUT_LIMIT {
        return None;
    }
    let raw: RawStatus = serde_json::from_slice(bytes).ok()?;
    let clean = |text: Option<String>| text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    match raw.logged_in? {
        false => Some(AuthStatus::default()),
        true if success => Some(AuthStatus { logged_in: true, email: clean(raw.email), subscription: clean(raw.subscription_type),
            pay_per_use: matches!(raw.auth_method.as_deref(), Some("api_key" | "api_key_helper" | "third_party")) }),
        true => None,
    }
}

/// How Claude is run for an account: with the `environment` nodes run Claude with and nothing else
/// inherited but HOME, PATH and the user, in HOME, with `CLAUDE_CONFIG_DIR` only for an account
/// that is not the default one.
pub fn command(executable: &Path, environment: &BTreeMap<String, String>, user_home: &Path, path: &str, username: &str, folder: Option<&Path>) -> Command {
    let mut command = Command::new(executable);
    command.env_clear().envs(environment).env("HOME", user_home).env("PATH", path).env("USER", username).env("LOGNAME", username).current_dir(user_home);
    match folder {
        Some(folder) => command.env("CLAUDE_CONFIG_DIR", folder).env("CLAUDE_HOME", folder),
        None => command.env_remove("CLAUDE_CONFIG_DIR").env_remove("CLAUDE_HOME"),
    };
    command
}

/// The `claude auth status --json` that tells the sign-in of the account whose folder is `folder`.
pub fn status_command(executable: &Path, environment: &BTreeMap<String, String>, user_home: &Path, path: &str, username: &str, folder: Option<&Path>) -> Command {
    let mut command = command(executable, environment, user_home, path, username, folder);
    command.args(["auth", "status", "--json"]);
    command
}

/// The `claude auth logout` that signs the account whose folder is `folder` out of Claude, which
/// removes its sign-in from the Keychain.
pub fn logout_command(executable: &Path, environment: &BTreeMap<String, String>, user_home: &Path, path: &str, username: &str, folder: &Path) -> Command {
    let mut command = command(executable, environment, user_home, path, username, Some(folder));
    command.args(["auth", "logout"]);
    command
}

pub fn read_status(success: bool, bytes: &[u8]) -> Result<AuthStatus, String> {
    parse_status(success, bytes).ok_or_else(|| "Claude Code's answer about its sign-in could not be read".to_owned())
}

#[cfg(test)]
#[path = "claude_account_tests.rs"]
mod tests;
