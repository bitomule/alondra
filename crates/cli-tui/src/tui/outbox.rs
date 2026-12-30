//! The file where the messages no Mac has confirmed yet wait, so closing or restarting the
//! terminal never loses what was written. The file holds every paired Mac's messages; each
//! instance reads and rewrites only its own.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::unsent::Draft;

pub const FILE: &str = "tui-outbox.json";

#[derive(Serialize, Deserialize)]
struct Entry {
    mac: Option<String>,
    draft: Draft,
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    entries: Vec<Entry>,
}

pub struct Outbox {
    path: PathBuf,
    mac: Option<String>,
}

impl Outbox {
    pub fn new(home: &Path, mac: Option<String>) -> Self {
        Outbox { path: home.join(FILE), mac }
    }

    pub fn load(&self) -> Vec<Draft> {
        read(&self.path).entries.into_iter().filter(|entry| entry.mac == self.mac).map(|entry| entry.draft).collect()
    }

    /// Replaces this Mac's messages in the file with `drafts`; an empty file is removed.
    pub fn save<'a>(&self, drafts: impl Iterator<Item = &'a Draft>) -> std::io::Result<()> {
        let mut stored = read(&self.path);
        stored.entries.retain(|entry| entry.mac != self.mac);
        stored.entries.extend(drafts.map(|draft| Entry { mac: self.mac.clone(), draft: draft.clone() }));
        if stored.entries.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        write(&self.path, &serde_json::to_vec_pretty(&stored)?)
    }
}

fn read(path: &Path) -> Stored {
    std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut random = [0u8; 8];
    // SAFETY: getentropy fills exactly the bytes it is given, at most 256.
    unsafe { libc::getentropy(random.as_mut_ptr().cast(), random.len()) };
    let suffix: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let temporary = path.with_extension(format!("tmp-{suffix}"));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

pub fn new_id() -> String {
    let mut random = [0u8; 8];
    // SAFETY: getentropy fills exactly the bytes it is given, at most 256.
    unsafe { libc::getentropy(random.as_mut_ptr().cast(), random.len()) };
    random.iter().map(|byte| format!("{byte:02x}")).collect()
}
