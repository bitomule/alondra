//! What Alondra knows about new versions of Claude Code, Codex and Antigravity: where to ask, what
//! an answer says, what is offered, the record of updates and the texts. Nothing here touches the
//! network or runs a program, and the time is always given.
// implements: program-updates
mod record;
mod texts;

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use alondra_foundation::program::{Arch, Channel, Install, Program, Ran};
pub use record::*;
pub use texts::*;

use crate::accounts::Provider;
use crate::model_catalog::Catalog;
use crate::Millis;

pub const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
pub const MAX_ANSWER_BYTES: usize = 1024 * 1024;
/// How long the automatic mode waits since this Mac first saw a version.
pub const AUTOMATIC_AFTER_MS: Millis = 24 * 3_600_000;

const CLAUDE_RELEASES: &str = "https://downloads.claude.ai/claude-code-releases";
const CODEX_CHANNEL: &str = "https://releases.openai.com/codex/channels/latest";
const ANTIGRAVITY_MANIFESTS: &str = "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";
const NPM_TAGS: &str = "https://registry.npmjs.org/-/package";
const BREW_CASKS: &str = "https://formulae.brew.sh/api/cask";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Text,
    DistTag(Channel),
    CodexRelease,
    Manifest,
    Cask,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    answer: Answer,
}

/// Why the newest version could not be known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "status", rename_all = "snake_case")]
pub enum CheckError {
    NoNetwork,
    Server(u16),
    NoVersion,
    TooLarge,
}

/// Where the newest version that this install can receive is asked for; none for an install Alondra
/// does not know.
pub fn request(program: Program, install: &Install, channel: Channel, arch: Arch) -> Option<Request> {
    let channel_name = match channel {
        Channel::Latest => "latest",
        Channel::Stable => "stable",
    };
    let (url, answer) = match (program, install) {
        (_, Install::Unknown) => return None,
        (_, Install::Cask { name, .. }) => (format!("{BREW_CASKS}/{name}.json"), Answer::Cask),
        (Program::ClaudeCode, Install::Own) => (format!("{CLAUDE_RELEASES}/{channel_name}"), Answer::Text),
        (Program::ClaudeCode, Install::Npm) => (format!("{NPM_TAGS}/@anthropic-ai/claude-code/dist-tags"), Answer::DistTag(channel)),
        (Program::Codex, Install::Own) => (CODEX_CHANNEL.to_owned(), Answer::CodexRelease),
        (Program::Codex, Install::Npm) => (format!("{NPM_TAGS}/@openai/codex/dist-tags"), Answer::DistTag(Channel::Latest)),
        (Program::Antigravity, Install::Own) => {
            let platform = match arch {
                Arch::AppleSilicon => "darwin_arm64",
                Arch::Intel => "darwin_amd64",
            };
            (format!("{ANTIGRAVITY_MANIFESTS}/{platform}.json"), Answer::Manifest)
        }
        (Program::Antigravity, Install::Npm) => return None,
    };
    Some(Request { url, answer })
}

impl Request {
    /// The version the body of a successful answer names, which can be a prerelease.
    pub fn newest(&self, body: &[u8]) -> Result<String, CheckError> {
        if body.len() > MAX_ANSWER_BYTES {
            return Err(CheckError::TooLarge);
        }
        let json = || serde_json::from_slice::<serde_json::Value>(body).ok();
        let field = |name: &str| json().and_then(|value| value.get(name)?.as_str().map(str::to_owned));
        let found = match self.answer {
            Answer::Text => std::str::from_utf8(body).ok().map(str::to_owned),
            Answer::DistTag(Channel::Latest) => field("latest"),
            Answer::DistTag(Channel::Stable) => field("stable"),
            Answer::CodexRelease => field("tag_name"),
            Answer::Manifest | Answer::Cask => field("version"),
        };
        found.and_then(|text| clean(text.trim())).ok_or(CheckError::NoVersion)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    numbers: (u64, u64, u64),
    release: bool,
}

/// `text` without the tag prefix of a release and without the build number Homebrew adds after a
/// comma, when what is left is a version.
fn clean(text: &str) -> Option<String> {
    let text = text.strip_prefix("rust-v").or_else(|| text.strip_prefix('v')).unwrap_or(text);
    let text = text.split(',').next()?;
    version(text).map(|_| text.to_owned())
}

fn version(text: &str) -> Option<Version> {
    let text = text.split(['+', ',']).next()?;
    let (numbers, prerelease) = match text.split_once('-') {
        Some((numbers, prerelease)) => (numbers, Some(prerelease)),
        None => (text, None),
    };
    Some(Version { numbers: crate::update::parse(numbers)?, release: prerelease.is_none() })
}

/// The version in what `--version` prints, as in `codex-cli 0.180.0` or `2.1.354 (Claude Code)`.
pub fn installed_version(output: &str) -> Option<String> {
    output.split_whitespace().find_map(clean)
}

/// Whether `candidate` is a release later than `installed`.
pub fn newer_release(candidate: &str, installed: &str) -> bool {
    matches!((version(candidate), version(installed)), (Some(candidate), Some(installed)) if candidate.release && candidate > installed)
}

fn same_version(one: &str, other: &str) -> bool {
    version(one).is_some() && version(one) == version(other)
}

/// Why the catalog marks `installed` of `program` as failing.
pub fn known_problem<'a>(program: Program, installed: &str, catalog: &'a Catalog) -> Option<&'a str> {
    catalog.broken.iter()
        .find(|broken| broken.program == program.id() && same_version(&broken.version, installed))
        .map(|broken| broken.reason.as_str())
}

/// The names of the models `newest` offers and `installed` does not.
pub fn models_brought(program: Program, installed: &str, newest: &str, catalog: &Catalog) -> Vec<String> {
    let (Some(installed), Some(newest)) = (version(installed), version(newest)) else { return Vec::new() };
    catalog.models.iter()
        .filter(|entry| provider_of(program) == entry.provider)
        .filter(|entry| entry.requires.as_deref().and_then(version)
            .is_some_and(|needed| needed > installed && needed <= newest))
        .map(|entry| entry.name.clone().unwrap_or_else(|| crate::model_label::model_label(&entry.model)))
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// No newest version is known.
    Unknown,
    UpToDate,
    Available { version: String, models: Vec<String> },
    /// The newest is marked as failing in the catalog.
    Failing { version: String, reason: String },
}

pub fn offer(program: Program, installed: &str, newest: Option<&str>, catalog: &Catalog) -> Offer {
    let Some(newest) = newest else { return Offer::Unknown };
    if !newer_release(newest, installed) {
        return Offer::UpToDate;
    }
    match known_problem(program, newest, catalog) {
        Some(reason) => Offer::Failing { version: newest.to_owned(), reason: reason.to_owned() },
        None => Offer::Available { version: newest.to_owned(), models: models_brought(program, installed, newest, catalog) },
    }
}

pub fn provider_of(program: Program) -> Provider {
    match program {
        Program::ClaudeCode => Provider::Claude,
        Program::Codex => Provider::Codex,
        Program::Antigravity => Provider::Antigravity,
    }
}

pub fn program_of(provider: Provider) -> Program {
    match provider {
        Provider::Claude => Program::ClaudeCode,
        Provider::Codex => Program::Codex,
        Provider::Antigravity => Program::Antigravity,
    }
}

/// The providers whose turns wait for an update, as the record in `home` says.
pub fn held_providers(home: &Path) -> BTreeSet<Provider> {
    let record = Record::read(home);
    Provider::ALL.into_iter().filter(|provider| record.holds_turns(program_of(*provider))).collect()
}

/// Whether the program of `provider` is being overwritten right now.
pub fn being_replaced(home: &Path, provider: Provider) -> bool {
    Record::read(home).replacing(program_of(provider))
}

#[cfg(test)]
#[path = "program_updates_tests.rs"]
mod tests;
