// implements: disk-gate
//! The volumes besides the Mac's own that each task writes to, and which of them is low. They come
//! from the folders where the task writes (its project's checkout, the worktrees of the project's
//! open tasks and the chosen worktrees folder), from where the links of that checkout and those
//! worktrees lead and from the paths its node named when it waited for the disk. A volume that
//! cannot be read or cannot take a build is never low. No build tool's settings are read.
use alondra_core::machine_incident::bytes_text;
use alondra_domain_model::{DomainState, Task, TaskId};
use alondra_engine_ports::disk::{BOOT_DATA, Disk, Space, Volume, low_lines};
use alondra_view_model::{Gauge, Lang, Level};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The latest paths a task's node named that are kept.
const NAMED_KEPT: usize = 8;

/// Where one task writes.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Places {
    /// Folders on their own volume and on those their links lead to.
    pub searched: Vec<PathBuf>,
    /// Paths that count only for the volume they are on.
    pub plain: Vec<PathBuf>,
}

/// The paths each task's node named when it waited for the disk, kept while the task is open.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct Named(BTreeMap<TaskId, Vec<PathBuf>>);

impl Named {
    pub fn add(&mut self, task: TaskId, path: PathBuf) {
        let paths = self.0.entry(task).or_default();
        paths.retain(|known| *known != path);
        paths.push(path);
        let over = paths.len().saturating_sub(NAMED_KEPT);
        paths.drain(..over);
    }

    /// Forgets those of the tasks that are `over`; returns whether any was.
    pub fn forget(&mut self, over: &dyn Fn(&TaskId) -> bool) -> bool {
        let before = self.0.len();
        self.0.retain(|task, _| !over(task));
        self.0.len() != before
    }

    pub fn of(&self, task: &TaskId) -> &[PathBuf] {
        self.0.get(task).map_or(&[], Vec::as_slice)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The folder each open task is launched from, as its launch plan said at the latest reading since
/// the last sample of the Mac. Read from the store before the gate is locked.
#[derive(Default)]
pub(crate) struct Checkouts {
    /// By task: the sample it was read after and the folder.
    read: BTreeMap<TaskId, (u64, Option<PathBuf>)>,
    sample: u64,
}

impl Checkouts {
    pub fn outdate(&mut self) {
        self.sample += 1;
    }

    /// The open tasks whose folder was not read since the last sample; forgets those of the tasks
    /// that are over.
    pub fn stale(&mut self, state: &DomainState) -> Vec<TaskId> {
        self.read.retain(|task, _| state.tasks.get(task).is_some_and(|task| !task.over()));
        state.tasks.iter().filter(|(id, task)| !task.over() && self.read.get(id).is_none_or(|(sample, _)| *sample != self.sample))
            .map(|(id, _)| id.clone()).collect()
    }

    pub fn learned(&mut self, task: TaskId, folder: Option<PathBuf>) {
        self.read.insert(task, (self.sample, folder));
    }

    pub fn folders(&self) -> BTreeMap<TaskId, PathBuf> {
        self.read.iter().filter_map(|(task, (_, folder))| Some((task.clone(), folder.clone()?))).collect()
    }
}

/// The checkouts and worktrees of each project's open tasks, gathered in one pass over the tasks.
pub(crate) struct Writers<'a> {
    state: &'a DomainState,
    checkouts: BTreeMap<TaskId, PathBuf>,
    projects: BTreeMap<&'a str, BTreeSet<PathBuf>>,
}

impl<'a> Writers<'a> {
    pub fn of(state: &'a DomainState, checkouts: BTreeMap<TaskId, PathBuf>) -> Self {
        let mut projects: BTreeMap<&str, BTreeSet<PathBuf>> = BTreeMap::new();
        for (id, task) in state.tasks.iter().filter(|(_, task)| !task.over()) {
            if let Some(project) = task.project.as_deref() {
                projects.entry(project).or_default().extend(folders(task, checkouts.get(id)));
            }
        }
        Self { state, checkouts, projects }
    }

    /// The project of `task` while it is open, so its places are those of every open task of it.
    pub fn project_of_open(&self, task: &TaskId) -> Option<&'a str> {
        self.state.tasks.get(task).filter(|task| !task.over()).and_then(|task| task.project.as_deref())
    }

    pub fn places(&self, id: &TaskId, worktrees_root: Option<&Path>, named: &Named) -> Places {
        let Some(task) = self.state.tasks.get(id) else { return Places::default() };
        let mut searched: BTreeSet<PathBuf> = folders(task, self.checkouts.get(id)).collect();
        searched.extend(task.project.as_deref().and_then(|project| self.projects.get(project)).into_iter().flatten().cloned());
        Places { searched: searched.into_iter().collect(), plain: worktrees_root.map(Path::to_path_buf).into_iter().chain(named.of(id).iter().cloned()).collect() }
    }
}

/// The checkout a task is launched from and its open worktrees.
fn folders<'a>(task: &'a Task, checkout: Option<&'a PathBuf>) -> impl Iterator<Item = PathBuf> + 'a {
    checkout.into_iter().cloned()
        .chain(task.open_worktrees().map(|(path, _)| PathBuf::from(path)))
        .filter(|folder| folder.is_absolute())
}

/// A low volume a task writes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LowVolume {
    pub name: String,
    pub mount: PathBuf,
    /// The folder, link or named path that leads to it.
    pub via: PathBuf,
    pub space: Space,
}

impl LowVolume {
    pub fn needed(&self) -> u64 {
        low_lines().usable
    }

    /// `via` as the user reads it, the home folder as `~`.
    pub fn via_text(&self) -> String {
        let home = std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_absolute() && home.parent().is_some());
        match home.and_then(|home| self.via.strip_prefix(home).ok()) {
            Some(rest) => format!("~/{}", rest.display()),
            None => self.via.display().to_string(),
        }
    }
}

/// The Mac's disk bar while `low` volumes are watched: the one with least free, by name.
pub(crate) fn disk_bar(low: &[LowVolume], lang: Lang) -> Option<Gauge> {
    let low = low.iter().min_by_key(|low| (low.space.shown_free(), &low.mount))?;
    let (free, total, name) = (low.space.shown_free(), low.space.total.max(1), &low.name);
    let (label, text) = match lang {
        Lang::En => ("Disk", format!("{} free on “{name}”", bytes_text(free, lang))),
        Lang::Es => ("Disco", format!("{} libres en «{name}»", bytes_text(free, lang))),
    };
    Some(Gauge {
        id: "disk".into(),
        label: label.into(),
        value: total.saturating_sub(free) as f64 / total as f64,
        text,
        detail: None,
        level: Level::Hot,
        parts: vec![],
        neutral: false,
    })
}

/// What was read of the disks since the latest sample of the Mac, so each folder and path is read
/// once between two samples, and which volumes were low, which need margin to count as fine again.
#[derive(Default)]
pub(crate) struct Readings {
    own: Option<Option<PathBuf>>,
    volumes: BTreeMap<PathBuf, Option<Volume>>,
    links: BTreeMap<PathBuf, Vec<PathBuf>>,
    low: BTreeSet<PathBuf>,
}

impl Readings {
    /// A new sample: everything is read again when next asked.
    pub fn forget(&mut self) {
        self.own = None;
        self.volumes.clear();
        self.links.clear();
    }

    /// The low volumes among those `places` lead to, the one with least free first.
    pub fn low(&mut self, disk: &dyn Disk, places: &Places) -> Vec<LowVolume> {
        let mut paths = vec![];
        for folder in &places.searched {
            paths.push(folder.clone());
            paths.extend(self.links.entry(folder.clone()).or_insert_with(|| disk.links(folder)).iter().cloned());
        }
        paths.extend(places.plain.iter().cloned());
        let own = self.own.get_or_insert_with(|| disk.volume(Path::new(BOOT_DATA)).or_else(|| disk.volume(Path::new("/"))).map(|volume| volume.mount)).clone();
        let mut found: Vec<LowVolume> = vec![];
        for via in paths {
            if let Some(mount) = disk.unmounted(&via) {
                if !found.iter().any(|low| low.mount == mount) {
                    found.push(LowVolume { name: Volume { mount: mount.clone(), space: Space { free: 0, purgeable: 0, total: 0 } }.name(), mount, via, space: Space { free: 0, purgeable: 0, total: 0 } });
                }
                continue;
            }
            let Some(volume) = self.volumes.entry(via.clone()).or_insert_with(|| disk.volume(&via)).clone() else { continue };
            if own.as_ref() == Some(&volume.mount) || found.iter().any(|low| low.mount == volume.mount) {
                continue;
            }
            if !volume.space.low(self.low.contains(&volume.mount)) {
                self.low.remove(&volume.mount);
                continue;
            }
            self.low.insert(volume.mount.clone());
            found.push(LowVolume { name: volume.name(), mount: volume.mount, via, space: volume.space });
        }
        found.sort_by(|a, b| a.space.shown_free().cmp(&b.space.shown_free()).then_with(|| a.mount.cmp(&b.mount)));
        found
    }
}
