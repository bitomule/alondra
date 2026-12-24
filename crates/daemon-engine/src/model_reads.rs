// implements: model-catalog
//! The version of Claude Code each account's models were last read with. A new version offers
//! other models, so the accounts read with another one read them again. Codex and Antigravity need
//! none: their own checks bring the models.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use alondra_core::accounts::{AccountId, Provider};
use alondra_engine_ports::agent_host::AgentHost;

use alondra_engine_kernel_api::sdk_backend::SdkOf as _;
use alondra_engine_ports::Runtime;

static WRITER: Mutex<()> = Mutex::new(());

fn path(home: &Path) -> PathBuf {
    home.join("model-reads.json")
}

/// The Claude Code release a probe would start now, none when it cannot be asked or run.
pub(crate) fn claude_version(domain: &dyn Runtime, home: &Path) -> Option<String> {
    let (backend, _) = domain.sdk()?;
    let hosts = domain.ports().port::<dyn AgentHost>()?;
    let backend = backend.for_provider(Provider::Claude, home).ok()?;
    backend.claude_version(&*hosts).ok()
}

pub(crate) fn read_with(home: &Path) -> BTreeMap<AccountId, String> {
    std::fs::read(path(home)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

pub(crate) fn record(home: &Path, account: &AccountId, version: &str) {
    let _writing = WRITER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut reads = read_with(home);
    reads.insert(account.clone(), version.to_owned());
    let target = path(home);
    let written = serde_json::to_vec(&reads).map_err(std::io::Error::from).and_then(|bytes| {
        let temporary = target.with_extension("json.tmp");
        std::fs::write(&temporary, bytes)?;
        std::fs::rename(&temporary, &target)
    });
    if let Err(why) = written {
        log!("could not record which Claude Code read the models: {why}");
    }
}
