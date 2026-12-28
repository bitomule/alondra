//! The adapter suite of who reads GitHub first and what a failed read waits.
use crate::cli::GhCli;
use alondra_core::clock::{self, VirtualRuntime};
use alondra_engine_ports::github_limit::{Budget, Origin, RateLimit, counted_as};
use alondra_engine_ports::github_reads::ReadChanges;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

/// A `gh` that logs the repository of each grouped read, holds it while `hold-<name>` exists and
/// answers the HTTP status written in `down-<name>` while it exists.
struct Scripted {
    directory: crate::test_support::Directory,
    gh: GhCli,
}

impl Scripted {
    fn new() -> Self {
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*directory).unwrap();
        let root: PathBuf = directory.to_path_buf();
        let program = directory.join("gh");
        std::fs::write(&program, format!(
            "#!/bin/sh\nfor arg in \"$@\"; do case \"$arg\" in name=*) name=${{arg#name=}};; esac; done\ncd {root}\necho \"start $name\" >> calls\n\
             while [ -e \"hold-$name\" ]; do sleep 0.01; done\nsleep 0.02\necho \"end $name\" >> calls\n\
             if [ -e \"down-$name\" ]; then printf 'HTTP/2.0 %s\\r\\n\\r\\n{{}}' \"$(cat down-$name)\"; exit 1; fi\n\
             printf 'HTTP/2.0 200 OK\\r\\n\\r\\n{{\"data\":{{\"repository\":{{\"p7\":{{\"state\":\"OPEN\",\"headRefOid\":\"a\",\"mergeable\":\"MERGEABLE\"}}}}}}}}'\n",
            root = root.display())).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        Self { gh: GhCli::at(program).without_limits(), directory }
    }

    fn fail(&self, name: &str, status: &str) {
        std::fs::write(self.directory.join(format!("down-{name}")), status).unwrap();
    }

    fn mark(&self, name: &str) {
        std::fs::write(self.directory.join(name), "").unwrap();
    }

    fn unmark(&self, name: &str) {
        std::fs::remove_file(self.directory.join(name)).unwrap();
    }

    fn log(&self) -> Vec<String> {
        std::fs::read_to_string(self.directory.join("calls")).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    fn started(&self) -> Vec<String> {
        self.log().iter().filter_map(|line| line.strip_prefix("start ").map(str::to_owned)).collect()
    }

    async fn until(&self, done: impl Fn(&[String]) -> bool) {
        while !done(&self.log()) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn read(&self, origin: Origin, name: &'static str) -> tokio::task::JoinHandle<bool> {
        let gh = self.gh.clone();
        tokio::spawn(async move { counted_as(origin, gh.read_prs("github.com", &format!("owner/{name}"), &[7])).await.is_ok() })
    }
}

// spec: github-reads/pace/a-press-overtakes-the-background [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_press_reads_github_while_the_background_waits_its_turn() {
    let world = Scripted::new();
    world.mark("hold-first");
    let mut reads = vec![world.read(Origin::Watcher, "first")];
    world.until(|log| !log.is_empty()).await;
    reads.extend(["b", "c", "d"].map(|name| world.read(Origin::Watcher, name)));
    tokio::time::sleep(Duration::from_millis(100)).await;
    reads.push(world.read(Origin::Press, "site"));
    world.until(|log| log.contains(&"end site".to_owned())).await;
    assert_eq!(world.started(), ["first", "site"]);
    world.unmark("hold-first");
    for read in reads {
        assert!(read.await.unwrap());
    }
    assert_eq!(world.started().len(), 5);
}

// spec: github-reads/pace/background-one-at-a-time [unit]
#[tokio::test(flavor = "multi_thread")]
async fn background_reads_go_one_at_a_time() {
    let world = Scripted::new();
    let reads = [(Origin::Watcher, "a"), (Origin::Verdicts, "b"), (Origin::Details, "c"), (Origin::Sweep, "d")].map(|(origin, name)| world.read(origin, name));
    for read in reads {
        assert!(read.await.unwrap());
    }
    let log = world.log();
    assert_eq!(log.len(), 8);
    for pair in log.chunks(2) {
        assert_eq!(pair[0].strip_prefix("start "), pair[1].strip_prefix("end "), "{log:?}");
    }
}

// spec: github-reads/pace/a-press-is-first-after-a-limit [unit]
#[tokio::test(flavor = "multi_thread")]
async fn the_first_call_after_a_limit_is_the_one_the_user_waits_for() {
    let world = Scripted::new();
    world.gh.pause_for_test(RateLimit { resumes: Some(clock::now_millis() + 500), ..RateLimit::primary("spent") }, Budget::Graphql);
    assert!(!world.read(Origin::Press, "site").await.unwrap());
    tokio::time::sleep(Duration::from_millis(600)).await;
    let background = ["a", "b", "c", "d"].map(|name| world.read(Origin::Watcher, name));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(world.started(), Vec::<String>::new(), "the background leaves the first turn to the press");
    assert!(world.read(Origin::Merger, "site").await.unwrap());
    for read in background {
        assert!(read.await.unwrap());
    }
    assert_eq!(world.started()[0], "site");
}

// spec: github-reads/pace/same-read-is-shared [unit]
#[tokio::test(flavor = "multi_thread")]
async fn two_parts_that_need_the_same_read_at_once_share_one_call() {
    let world = Scripted::new();
    world.mark("hold-site");
    let watcher = world.read(Origin::Watcher, "site");
    world.until(|log| !log.is_empty()).await;
    let verdicts = world.read(Origin::Verdicts, "site");
    tokio::time::sleep(Duration::from_millis(100)).await;
    world.unmark("hold-site");
    assert!(watcher.await.unwrap() && verdicts.await.unwrap());
    assert_eq!(world.started(), ["site"]);
}

/// The minutes of an hour at which the background's reads of `name` reached GitHub.
async fn minutes_read(world: &Scripted, name: &str, minutes: std::ops::RangeInclusive<u32>) -> Vec<u32> {
    let mut read = vec![];
    for minute in minutes {
        let before = world.started().len();
        world.gh.invalidate("github.com", &format!("owner/{name}"));
        let _ = counted_as(Origin::Watcher, world.gh.read_prs("github.com", &format!("owner/{name}"), &[7])).await;
        if world.started().len() > before {
            read.push(minute);
        }
        clock::advance(Duration::from_secs(60)).await;
    }
    read
}

// spec: github-reads/pace/failed-read-waits-longer-each-time [unit]
#[test]
fn a_read_github_answers_with_an_error_waits_longer_each_time() {
    VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        for status in ["502 Bad Gateway", "404 Not Found"] {
            let world = Scripted::new();
            world.fail("site", status);
            assert_eq!(minutes_read(&world, "site", 0..=60).await, [0, 1, 3, 7, 15, 31, 47], "{status}");
            assert_eq!(minutes_read(&world, "app", 0..=9).await, (0..=9).collect::<Vec<_>>(), "{status}");
        }
    });
}

// spec: github-reads/pace/a-press-does-not-wait-for-a-failed-read [unit]
#[test]
fn a_press_asks_at_once_and_the_background_goes_back_to_its_pace() {
    VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let world = Scripted::new();
        world.fail("site", "502 Bad Gateway");
        minutes_read(&world, "site", 0..=20).await;
        world.unmark("down-site");
        world.gh.invalidate("github.com", "owner/site");
        assert!(counted_as(Origin::Press, world.gh.read_prs("github.com", "owner/site", &[7])).await.is_ok());
        assert_eq!(minutes_read(&world, "site", 0..=4).await, [0, 1, 2, 3, 4]);
    });
}
