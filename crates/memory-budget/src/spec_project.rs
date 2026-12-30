// implements: daemon-memory
//! A project of the size of a large one: 3,000 rules, and a ledger of 40 MB in 4,500 files that the
//! clone and its `origin` hold.
use crate::test_support::Directory;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const COMPONENTS: usize = 30;
const RULES_EACH: usize = 100;
const LEDGER_FILES: usize = 4_500;
const LEDGER_FILE_BYTES: usize = 9_300;
const LEDGER: &str = "refs/probata/ledger";

const SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\nignore = ['Cargo.lock']\n";
const METHODS: &str = "[runner.unit]\npath = \"tools/runner.sh\"\n";

pub struct Project {
    pub dir: Directory,
    pub root: PathBuf,
    recorded: std::cell::Cell<usize>,
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = command(dir, args).output().expect("git runs");
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command.current_dir(dir).args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "-c", "maintenance.auto=false"]).args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
    command
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder is made");
    std::fs::write(file, text).expect("the file is written");
}

impl Project {
    pub fn new() -> Self {
        let dir = Directory::new();
        let root = dir.join("repo");
        std::fs::create_dir_all(&root).expect("the repository is made");
        git(&root, &["init", "-q", "-b", "main"]);
        write(&root, "alondra.toml", SETTINGS);
        write(&root, "specs/probata.toml", METHODS);
        write(&root, "README.md", "Shop\n");
        let mut ids = vec![];
        for component in 0..COMPONENTS {
            let mut rules = format!("Feature: Part {component}\n");
            let mut tests = String::new();
            let terms = "and the terms the buyer agreed to when the order was placed still hold, ".repeat(10);
            for rule in 0..RULES_EACH {
                rules.push_str(&format!("\n  @unit\n  Scenario: Order {rule} of part {component} is paid\n    Given an order of {rule} EUR that waits for its payment\n    When the buyer pays it with a card {terms}\n    Then the order is paid and the buyer gets its receipt\n"));
                let reference = format!("part-{component}/order-{rule}-of-part-{component}-is-paid");
                tests.push_str(&format!("// {}: {reference}\nfn pays_{rule}() {{}}\n", "spec"));
                ids.push(format!("\"{reference}[unit]\""));
            }
            write(&root, &format!("specs/part-{component}/part-{component}.feature"), &rules);
            write(&root, &format!("tests/part_{component}.rs"), &tests);
            write(&root, &format!("src/part_{component}.rs"), &format!("// {}: part-{component}\nfn pay() {{}}\n", "implements"));
        }
        let reply = format!("{{\"protocol\":\"probata.methods/1\",\"tasks\":[{{\"id\":\"all\",\"satisfies\":[{}],\"inputs\":[],\"payload\":{{}}}}]}}\n", ids.join(","));
        write(&root, "tools/reply.json", &reply);
        write(&root, "tools/runner.sh", "#!/bin/sh\nread -r request\ncat \"$(dirname \"$0\")/reply.json\"\n");
        std::fs::set_permissions(root.join("tools/runner.sh"), std::fs::Permissions::from_mode(0o755)).expect("the runner runs");
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-q", "-m", "Shop"]);
        let project = Self { root: root.canonicalize().expect("the repository is there"), dir, recorded: Default::default() };
        project.fill_ledger();
        git(&project.dir.join("."), &["init", "-q", "--bare", "origin.git"]);
        git(&project.root, &["remote", "add", "origin", project.dir.join("origin.git").to_str().expect("a path")]);
        git(&project.root, &["push", "-q", "origin", "main", &format!("{LEDGER}:{LEDGER}")]);
        git(&project.root, &["update-ref", "refs/probata/remotes/origin/ledger", LEDGER]);
        git(&project.root, &["update-ref", "refs/remotes/origin/main", "main"]);
        project
    }

    pub fn head(&self, worktree: &Path) -> String {
        git(worktree, &["rev-parse", "HEAD"])
    }

    /// A worktree of its own, one commit past `main`.
    pub fn worktree(&self, n: usize) -> PathBuf {
        let path = self.dir.join(&format!("worktree-{n}"));
        git(&self.root, &["worktree", "add", "-q", "-b", &format!("work-{n}"), path.to_str().expect("a path")]);
        write(&path, "README.md", &format!("Shop {n}\n"));
        git(&path, &["commit", "-q", "-am", &format!("Work {n}")]);
        path.canonicalize().expect("the worktree is there")
    }

    /// One more result in the ledger of the clone, as a test that just passed leaves it.
    pub fn record(&self) {
        let n = self.recorded.get();
        self.recorded.set(n + 1);
        self.import(&format!("from {LEDGER}^0\nM 100644 inline recorded/{n}.json\ndata 3\n{{}}\n"));
    }

    fn fill_ledger(&self) {
        let evidence = "a line of what the judge read and why the rule holds; ".repeat(LEDGER_FILE_BYTES / 54);
        let entry = format!("{{\"format\":1,\"entries\":[{{\"fingerprint\":\"f\",\"verdict\":\"met\",\"evidence\":[\"{evidence}\"]}}]}}\n");
        let files: String = (0..LEDGER_FILES)
            .map(|n| format!("M 100644 inline part-{}/composition/kept-{n}.json\ndata {}\n{entry}", n % COMPONENTS, entry.len()))
            .collect();
        self.import(&files);
    }

    fn import(&self, changes: &str) {
        let mut import = command(&self.root, &["fast-import", "--quiet", "--date-format=now"]).stdin(Stdio::piped()).spawn().expect("git runs");
        let stream = format!("commit {LEDGER}\ncommitter Probata <probata@localhost> now\ndata 7\nresults\n{changes}\n");
        import.stdin.take().expect("its input").write_all(stream.as_bytes()).expect("git reads the ledger");
        assert!(import.wait().expect("git ends").success());
    }
}
