// implements: direct-connection
//! The iroh endpoints this Mac's devices said hello from, with the hello's signature. A terminal
//! paired directly has no account to bind its endpoint at the relay with, so the iroh relay would
//! not let it in; this Mac binds it there instead, carrying the device's own hello as its proof.
//! Also what devices need to dial this Mac's endpoint: its direct addresses and its iroh relay,
//! the last of which is kept for the next start.
// implements: direct-connection/restart
use crate::locks::Poisonable as _;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const FILE: &str = "iroh-terminals.json";
const RELAY_FILE: &str = "iroh-relay.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub node: String,
    pub signature: String,
    /// The endpoint key's own proof for the relay, from a device that sends one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_proof: Option<String>,
}

pub struct IrohTerminals {
    path: Option<PathBuf>,
    /// A holder that panics leaves it whole, so it is recovered: a retain and an insert, then a
    /// save whose failure memory already outlives.
    hellos: Mutex<BTreeMap<String, Hello>>,
    /// A holder that panics leaves it whole, so it is recovered: one assignment.
    dial: Mutex<Dial>,
}

/// How a device reaches this Mac's endpoint besides its ID.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dial {
    pub addresses: Vec<String>,
    pub relay: Option<String>,
}

/// The iroh relay of the last run of the daemon at `home`.
pub(crate) fn saved_relay(home: &Path) -> Option<String> {
    let saved = std::fs::read(home.join(RELAY_FILE)).ok()?;
    let saved: String = serde_json::from_slice(&saved).ok()?;
    crate::iroh_endpoint::relay_url(&saved).is_ok().then_some(saved)
}

impl IrohTerminals {
    /// A missing or unreadable file means no endpoint is known until its device says hello again.
    pub fn open(home: &Path) -> Self {
        let path = home.join(FILE);
        let hellos = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { path: Some(path), hellos: Mutex::new(hellos), dial: Mutex::default() }
    }

    pub fn empty() -> Self {
        Self { path: None, hellos: Mutex::default(), dial: Mutex::default() }
    }

    /// Notes the endpoint `device_id` proved itself from. True when its endpoint changed or it
    /// brings its first `node_proof`; a later hello without one keeps the proof already held.
    pub fn record(&self, device_id: &str, hello: Hello) -> Result<bool> {
        let mut hellos = self.hellos.lock_or_recover("the iroh terminals");
        let known = hellos
            .get(device_id)
            .is_some_and(|known| known.node == hello.node && (known.node_proof.is_some() || hello.node_proof.is_none()));
        if known {
            return Ok(false);
        }
        hellos.retain(|_, known| known.node != hello.node);
        hellos.insert(device_id.to_owned(), hello);
        self.save(&hellos)?;
        Ok(true)
    }

    /// The last hello of every device `keep` accepts; the others are forgotten.
    pub fn hellos(&self, keep: impl Fn(&str) -> bool) -> BTreeMap<String, Hello> {
        let mut hellos = self.hellos.lock_or_recover("the iroh terminals");
        let before = hellos.len();
        hellos.retain(|device_id, _| keep(device_id));
        if hellos.len() != before
            && let Err(error) = self.save(&hellos)
        {
            log!("iroh terminals not saved: {error:#}");
        }
        hellos.clone()
    }

    /// The iroh relay of the last run; one that cannot be read is as if there were none.
    pub fn saved_relay(&self) -> Option<String> {
        saved_relay(self.path.as_ref()?.parent()?)
    }

    /// Keeps the iroh relay the relay named for the next start, or forgets it when it named none.
    pub fn save_relay(&self, relay: Option<&str>) -> Result<()> {
        let Some(path) = self.path.as_ref().map(|path| path.with_file_name(RELAY_FILE)) else { return Ok(()) };
        let Some(relay) = relay else {
            return match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error).context("forget the iroh relay"),
                _ => Ok(()),
            };
        };
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, serde_json::to_vec(relay)?).context("write the iroh relay")?;
        std::fs::rename(&temporary, path).context("replace the iroh relay")
    }

    fn save(&self, hellos: &BTreeMap<String, Hello>) -> Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec(hellos)?).context("write iroh terminals")?;
        std::fs::rename(&temporary, path).context("replace iroh terminals")?;
        Ok(())
    }

    pub fn dial(&self) -> Dial {
        self.dial.lock_or_recover("the iroh dial").clone()
    }

    pub fn set_dial(&self, change: impl FnOnce(&mut Dial)) {
        change(&mut self.dial.lock_or_recover("the iroh dial"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello(node: &str) -> Hello {
        Hello { node: node.into(), signature: format!("signed-{node}"), node_proof: None }
    }

    #[test]
    fn a_device_keeps_one_endpoint_and_an_endpoint_one_device_across_restarts() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*home).unwrap();
        let terminals = IrohTerminals::open(&home);
        assert!(terminals.record("client-a", hello("node-1")).unwrap());
        assert!(!terminals.record("client-a", hello("node-1")).unwrap());
        assert!(terminals.record("client-a", hello("node-2")).unwrap());
        assert!(terminals.record("client-b", hello("node-2")).unwrap());
        let reopened = IrohTerminals::open(&home);
        assert_eq!(reopened.hellos(|_| true), BTreeMap::from([("client-b".into(), hello("node-2"))]));
    }

    #[test]
    fn a_device_no_longer_kept_is_forgotten_on_disk_too() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*home).unwrap();
        let terminals = IrohTerminals::open(&home);
        terminals.record("client-a", hello("node-1")).unwrap();
        terminals.record("client-b", hello("node-2")).unwrap();
        assert_eq!(terminals.hellos(|id| id == "client-b").len(), 1);
        assert_eq!(IrohTerminals::open(&home).hellos(|_| true), BTreeMap::from([("client-b".into(), hello("node-2"))]));
    }

    #[test]
    fn a_first_proof_counts_as_a_change_and_a_hello_without_one_keeps_it() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*home).unwrap();
        let terminals = IrohTerminals::open(&home);
        let proven = Hello { node_proof: Some("proof".into()), ..hello("node-1") };
        assert!(terminals.record("client-a", hello("node-1")).unwrap());
        assert!(terminals.record("client-a", proven.clone()).unwrap());
        assert!(!terminals.record("client-a", proven.clone()).unwrap());
        assert!(!terminals.record("client-a", hello("node-1")).unwrap());
        assert_eq!(IrohTerminals::open(&home).hellos(|_| true), BTreeMap::from([("client-a".into(), proven)]));
    }

    #[test]
    fn a_file_written_before_proofs_is_read_and_a_hello_without_one_is_written_the_same() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*home).unwrap();
        let stored = r#"{"client-a":{"node":"node-1","signature":"signed-node-1"}}"#;
        std::fs::write(home.join(FILE), stored).unwrap();
        let terminals = IrohTerminals::open(&home);
        assert_eq!(terminals.hellos(|_| true), BTreeMap::from([("client-a".into(), hello("node-1"))]));
        terminals.record("client-a", hello("node-2")).unwrap();
        terminals.record("client-a", hello("node-1")).unwrap();
        assert_eq!(std::fs::read_to_string(home.join(FILE)).unwrap(), stored);
    }
}
