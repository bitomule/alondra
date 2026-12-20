use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;
use crate::test_support::Directory;

const BOUNDARY: &str = include_str!("../../../../specs/rollback/boundary.toml");

struct Fake {
    events: RefCell<Vec<String>>,
    service: RefCell<Option<String>>,
    signature_fails: Option<&'static str>,
    preflight_refusal: Option<&'static str>,
    service_stuck: bool,
    started: Instant,
    elapsed: Cell<Duration>,
}

impl Fake {
    fn new() -> Self {
        Self {
            events: RefCell::default(),
            service: RefCell::new(None),
            signature_fails: None,
            preflight_refusal: None,
            service_stuck: false,
            started: Instant::now(),
            elapsed: Cell::default(),
        }
    }

    fn happened(&self, event: &str) -> usize {
        self.events.borrow().iter().filter(|seen| seen.as_str() == event).count()
    }
}

impl System for Fake {
    fn archive_entries(&self, archive: &Path) -> Result<Vec<String>> {
        let text = std::fs::read_to_string(archive)?;
        Ok(text.lines().skip(1).map(str::to_owned).collect())
    }

    fn extract(&self, archive: &Path, into: &Path) -> Result<()> {
        let version = std::fs::read_to_string(archive)?.lines().next().unwrap_or_default().to_owned();
        self.events.borrow_mut().push(format!("extract {version}"));
        for name in BINARIES {
            std::fs::write(into.join(name), &version)?;
        }
        std::fs::create_dir_all(into.join("sdk"))?;
        std::fs::write(into.join("sdk/alondra-host"), &version)?;
        for name in ["plugin", "codex"] {
            std::fs::create_dir_all(into.join(name))?;
        }
        std::fs::write(into.join("LICENSE.md"), "license")?;
        Ok(())
    }

    fn verify_signature(&self, binary: &Path) -> Result<()> {
        match self.signature_fails {
            Some(name) if binary.file_name().is_some_and(|file| file == name) => anyhow::bail!("signature does not verify"),
            _ => Ok(()),
        }
    }

    fn reported_version(&self, binary: &Path) -> Result<String> {
        Ok(std::fs::read_to_string(binary)?)
    }

    fn preflight(&self, _daemon: &Path) -> Result<(), String> {
        self.preflight_refusal.map_or(Ok(()), |reason| Err(reason.to_owned()))
    }

    fn repair_service(&self, cli: &Path) -> Result<(), Vec<String>> {
        let version = std::fs::read_to_string(cli).map_err(|e| vec![e.to_string()])?;
        self.events.borrow_mut().push(format!("repair {version}"));
        if !self.service_stuck {
            *self.service.borrow_mut() = Some(version);
        }
        Ok(())
    }

    fn restart_service(&self) -> Result<(), String> {
        self.events.borrow_mut().push("restart outside the repair".into());
        Ok(())
    }

    fn service_info(&self) -> Option<Value> {
        let version = self.service.borrow().clone()?;
        Some(json!({"version": version, "update": {}, "supervised": true}))
    }

    fn now(&self) -> Instant {
        self.started + self.elapsed.get()
    }

    fn sleep(&self, time: Duration) {
        self.elapsed.set(self.elapsed.get() + time);
    }
}

struct World {
    root: Directory,
    layout: Layout,
}

impl World {
    fn installed(version: &str) -> Self {
        crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
        let root = Directory::new();
        std::fs::create_dir_all(&*root).unwrap();
        let layout = Layout { prefix: root.join("brew"), cache: root.join("cache") };
        let keg = keg_of(&layout.prefix, version);
        std::fs::create_dir_all(keg.join("bin")).unwrap();
        for name in BINARIES {
            std::fs::write(keg.join("bin").join(name), version).unwrap();
        }
        std::fs::create_dir_all(layout.prefix.join("opt")).unwrap();
        std::fs::create_dir_all(layout.prefix.join("bin")).unwrap();
        std::os::unix::fs::symlink(format!("../Cellar/alondra/{version}"), layout.prefix.join("opt/alondra")).unwrap();
        for name in BINARIES {
            std::os::unix::fs::symlink(format!("../Cellar/alondra/{version}/bin/{name}"), layout.prefix.join("bin").join(name)).unwrap();
        }
        Self { root, layout }
    }

    fn cached(self, versions: &[&str]) -> Self {
        for version in versions {
            self.cache(version, "archive");
        }
        self
    }

    fn cache(&self, version: &str, body: &str) {
        let folder = self.layout.cache.join(version);
        std::fs::create_dir_all(&folder).unwrap();
        let name = format!("alondra-{version}-{TARGET}.tar.gz");
        let archive = format!("{version}\n{body}\n");
        let checksum = sha256_hex(archive.as_bytes());
        std::fs::write(folder.join(&name), archive).unwrap();
        let manifest = json!({"schema": 1, "version": version, "archives": {name: checksum}});
        std::fs::write(folder.join(MANIFEST), manifest.to_string()).unwrap();
    }

    fn tamper(&self, version: &str) {
        let archive = self.layout.cache.join(version).join(format!("alondra-{version}-{TARGET}.tar.gz"));
        std::fs::write(archive, format!("{version}\nother bytes\n")).unwrap();
    }

    fn links_point_to(&self) -> String {
        installed_version(&self.layout.prefix).unwrap()
    }

    fn bin_target(&self, name: &str) -> PathBuf {
        std::fs::read_link(self.layout.prefix.join("bin").join(name)).unwrap()
    }

    fn pinned(&self) -> bool {
        pin_of(&self.layout.prefix).symlink_metadata().is_ok()
    }

    fn run(&self, fake: &Fake, request: Request) -> (Result<()>, String) {
        let mut out = Vec::new();
        let result = rollback(&self.layout, fake, &request, &mut out);
        let _ = &self.root;
        (result, String::from_utf8(out).unwrap())
    }
}

fn error_text(result: Result<()>) -> String {
    format!("{:#}", result.expect_err("the command must fail"))
}

// spec: rollback/boundary/depends-on-no-component [unit]
#[test]
fn the_rollback_depends_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}

// spec: rollback/previous-version/previous-version-is-chosen [unit]
// spec: rollback/previous-version/both-versions-checked [unit]
#[test]
fn the_highest_cached_version_below_the_installed_one_is_installed() {
    let world = World::installed("0.3.95").cached(&["0.3.93", "0.3.94", "0.3.95", "0.3.96"]);
    let fake = Fake::new();
    let (result, output) = world.run(&fake, Request::Previous);
    result.unwrap();
    assert_eq!(world.links_point_to(), "0.3.94");
    assert_eq!(world.bin_target("alondra"), Path::new("../Cellar/alondra/0.3.94/bin/alondra"));
    assert!(output.contains("Installed alondra 0.3.94"), "{output}");
    assert!(output.contains("alondra 0.3.94 runs as client and service"), "{output}");
    assert_eq!(fake.happened("extract 0.3.94"), 1);
    assert!(keg_of(&world.layout.prefix, "0.3.94").join("libexec/alondra/sdk/alondra-host").is_file());
    assert!(!rack(&world.layout.prefix).join(".rollback-0.3.94").exists());
}

// spec: rollback/previous-version/explicit-version [unit]
#[test]
fn a_chosen_cached_version_is_installed() {
    let world = World::installed("0.3.95").cached(&["0.3.93", "0.3.94"]);
    let (result, _) = world.run(&Fake::new(), Request::To("0.3.93".into()));
    result.unwrap();
    assert_eq!(world.links_point_to(), "0.3.93");
}

// spec: rollback/previous-version/no-older-version [unit]
#[test]
fn nothing_older_cached_leaves_the_install_alone() {
    let world = World::installed("0.3.93").cached(&["0.3.93"]);
    let fake = Fake::new();
    let (result, _) = world.run(&fake, Request::Previous);
    assert!(error_text(result).contains("No older version is cached"));
    assert_eq!(world.links_point_to(), "0.3.93");
    assert!(fake.events.borrow().is_empty());
}

// spec: rollback/previous-version/tampered-archive-refused [unit]
#[test]
fn an_archive_that_differs_from_its_manifest_is_refused() {
    let world = World::installed("0.3.95").cached(&["0.3.94"]);
    world.tamper("0.3.94");
    let (result, _) = world.run(&Fake::new(), Request::Previous);
    assert!(error_text(result).contains("checksum mismatch"));
    assert_eq!(world.links_point_to(), "0.3.95");
    assert!(!keg_of(&world.layout.prefix, "0.3.94").exists());
    assert!(!world.pinned());
}

// spec: rollback/previous-version/tampered-archive-refused [unit]
#[test]
fn an_archive_with_a_path_outside_the_keg_is_refused() {
    let world = World::installed("0.3.95");
    world.cache("0.3.94", "../escape");
    let (result, _) = world.run(&Fake::new(), Request::Previous);
    assert!(error_text(result).contains("unsafe path"));
    assert_eq!(world.links_point_to(), "0.3.95");
}

// spec: rollback/previous-version/signature-verified [unit]
#[test]
fn a_binary_that_does_not_verify_is_refused_naming_it() {
    let world = World::installed("0.3.95").cached(&["0.3.94"]);
    let fake = Fake { signature_fails: Some("alondrad-launcher"), ..Fake::new() };
    let (result, _) = world.run(&fake, Request::Previous);
    let text = error_text(result);
    assert!(text.contains("alondrad-launcher") && text.contains("not signed by the release team"), "{text}");
    assert_eq!(world.links_point_to(), "0.3.95");
    assert!(!keg_of(&world.layout.prefix, "0.3.94").exists());
    assert!(!rack(&world.layout.prefix).join(".rollback-0.3.94").exists());
}

// spec: rollback/previous-version/signature-verified [unit]
#[test]
fn a_host_of_another_team_is_refused() {
    let world = World::installed("0.3.95").cached(&["0.3.94"]);
    let fake = Fake { signature_fails: Some("alondra-host"), ..Fake::new() };
    let (result, _) = world.run(&fake, Request::Previous);
    assert!(error_text(result).contains("alondra-host"));
    assert_eq!(world.links_point_to(), "0.3.95");
}

// spec: rollback/previous-version/signature-verified [unit]
#[test]
fn only_a_developer_id_signature_of_the_release_team_is_accepted() {
    let release = "Authority=Developer ID Application: Release Team (658YBSK6MG)\nTeamIdentifier=658YBSK6MG\n";
    let other_team = "Authority=Developer ID Application: Someone (ABCDE12345)\nTeamIdentifier=ABCDE12345\n";
    let not_developer_id = "Authority=Apple Development: Someone (658YBSK6MG)\nTeamIdentifier=658YBSK6MG\n";
    assert!(system::signed_by_release_team(release));
    assert!(!system::signed_by_release_team(other_team));
    assert!(!system::signed_by_release_team(not_developer_id));
}

// spec: rollback/previous-version/preflight-refusal-keeps-install [unit]
#[test]
fn a_daemon_that_refuses_this_home_is_not_installed() {
    let world = World::installed("0.3.95").cached(&["0.3.94"]);
    let fake = Fake { preflight_refusal: Some("stored data is newer"), ..Fake::new() };
    let (result, _) = world.run(&fake, Request::Previous);
    assert!(error_text(result).contains("stored data is newer"));
    assert_eq!(world.links_point_to(), "0.3.95");
    assert_eq!(fake.happened("repair 0.3.94"), 0);
    assert!(!world.pinned());
}

// spec: rollback/previous-version/service-restarted-under-launchd [unit]
// spec: rollback/previous-version/no-daemon-no-network [unit]
#[test]
fn the_service_is_repaired_once_by_the_restored_client_and_nothing_else_starts_it() {
    let world = World::installed("0.3.95").cached(&["0.3.94"]);
    let fake = Fake::new();
    world.run(&fake, Request::Previous).0.unwrap();
    assert_eq!(*fake.events.borrow(), ["extract 0.3.94", "repair 0.3.94"]);
    assert_eq!(world.links_point_to(), "0.3.94");
}

// spec: rollback/previous-version/failed-service-restores [unit]
#[test]
fn a_service_that_never_reports_the_version_restores_the_install() {
    let world = World::installed("0.3.95").cached(&["0.3.94"]);
    let fake = Fake { service_stuck: true, ..Fake::new() };
    let (result, _) = world.run(&fake, Request::Previous);
    assert!(error_text(result).contains("did not reach 0.3.94"));
    assert_eq!(world.links_point_to(), "0.3.95");
    assert_eq!(world.bin_target("alondra"), Path::new("../Cellar/alondra/0.3.95/bin/alondra"));
    assert!(!world.pinned());
    assert_eq!(fake.happened("repair 0.3.94"), 1);
    assert_eq!(fake.happened("repair 0.3.95"), 1);
}

// spec: rollback/previous-version/updates-held [unit] rollback/previous-version/updates-held-2 [unit]
#[test]
fn updates_stay_held_until_released() {
    let world = World::installed("0.3.95").cached(&["0.3.94"]);
    world.run(&Fake::new(), Request::Previous).0.unwrap();
    assert!(world.pinned());
    let pin = std::fs::read_link(pin_of(&world.layout.prefix)).unwrap();
    assert_eq!(pin, Path::new("../../../Cellar/alondra/0.3.94"));
    assert!(pin_of(&world.layout.prefix).parent().unwrap().join(&pin).is_dir());
    let (result, output) = world.run(&Fake::new(), Request::Release);
    result.unwrap();
    assert!(output.contains("Updates resume"), "{output}");
    assert!(!world.pinned());
    assert_eq!(world.links_point_to(), "0.3.94");
}
