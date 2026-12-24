//! The disk of a test: every folder is on the Mac's own disk, with the room a test gives it, but
//! those a test puts on another volume or links to one. No disk of the Mac is read.
use alondra_engine_ports::disk::{Disk, Space, Volume};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

const GB: u64 = 1_000_000_000;

/// Plenty of room: no admission line is near it.
pub const ROOMY: Space = Space { free: 400 * GB, purgeable: 0, total: 500 * GB };

/// Where the doubled Mac mounts its own disk.
pub const OWN_MOUNT: &str = "/";

pub struct Disks {
    state: Mutex<State>,
}

struct State {
    own: Space,
    /// By where each is mounted; none for one that cannot be read.
    volumes: BTreeMap<PathBuf, Option<Space>>,
    /// Each link and where it leads.
    links: BTreeMap<PathBuf, PathBuf>,
    unmounted: BTreeSet<PathBuf>,
    links_read: BTreeMap<PathBuf, usize>,
}

impl Default for Disks {
    fn default() -> Self {
        Self { state: Mutex::new(State { own: ROOMY, volumes: BTreeMap::new(), links: BTreeMap::new(), unmounted: BTreeSet::new(), links_read: BTreeMap::new() }) }
    }
}

impl Disks {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The space of the Mac's own disk from now on.
    pub fn set_own(&self, space: Space) {
        self.state().own = space;
    }

    /// Every path under `mount` is on a volume of its own with `space` from now on.
    pub fn set_volume(&self, mount: impl Into<PathBuf>, space: Space) {
        self.state().volumes.insert(mount.into(), Some(space));
    }

    /// The volume mounted at `mount` cannot be read from now on.
    pub fn unreadable(&self, mount: impl Into<PathBuf>) {
        self.state().volumes.insert(mount.into(), None);
    }

    /// The volume mounted at `mount` is not mounted from now on: its paths have no room.
    pub fn unmount(&self, mount: impl Into<PathBuf>) {
        self.state().unmounted.insert(mount.into());
    }

    /// The volume mounted at `mount` is mounted again.
    pub fn mount(&self, mount: impl Into<PathBuf>) {
        self.state().unmounted.remove(&mount.into());
    }

    /// `link` is a link that leads to `target` from now on.
    pub fn link(&self, link: impl Into<PathBuf>, target: impl Into<PathBuf>) {
        self.state().links.insert(link.into(), target.into());
    }

    /// How many times the links of `folder` were read.
    pub fn links_read(&self, folder: &Path) -> usize {
        self.state().links_read.get(folder).copied().unwrap_or(0)
    }
}

impl Disk for Disks {
    fn space(&self, path: &Path) -> Option<Space> {
        path.exists().then(|| self.state().own)
    }

    fn volume(&self, path: &Path) -> Option<Volume> {
        let state = self.state();
        let followed = state.links.iter().find_map(|(link, target)| Some(target.join(path.strip_prefix(link).ok()?)));
        let path = followed.as_deref().unwrap_or(path);
        match state.volumes.iter().filter(|(mount, _)| path.starts_with(mount)).max_by_key(|(mount, _)| mount.as_os_str().len()) {
            Some((mount, space)) => space.map(|space| Volume { mount: mount.clone(), space }),
            None => path.is_absolute().then(|| Volume { mount: OWN_MOUNT.into(), space: state.own }),
        }
    }

    fn unmounted(&self, path: &Path) -> Option<PathBuf> {
        self.state().unmounted.iter().find(|mount| path.starts_with(mount)).cloned()
    }

    fn links(&self, folder: &Path) -> Vec<PathBuf> {
        let mut state = self.state();
        *state.links_read.entry(folder.to_path_buf()).or_default() += 1;
        state.links.keys().filter(|link| link.parent() == Some(folder) || link.parent().is_some_and(|hidden| hidden.parent() == Some(folder))).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_disks_keep_the_contract_of_the_macs() {
        crate::contract::disk(&Disks::default());
    }
}
