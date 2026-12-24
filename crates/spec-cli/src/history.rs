// implements: spec-cli
//! The versions of a repository that git keeps, read from its objects without checking them out.
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;

use alondra_spec_engine::{Files, content_digest};
use anyhow::{Context, Result, bail};

const REGULAR_FILES: [&str; 2] = ["100644", "100755"];
/// The contents kept in memory: a tree can hold far more than this in captures, which are only
/// ever fingerprinted.
const KEPT_BYTES: usize = 128 * 1024 * 1024;
/// The size of a file whose contents are kept when it is first hashed: the engine reads specs,
/// boundaries, ledger entries and test files, all far smaller.
const KEPT_FILE_BYTES: usize = 256 * 1024;

/// One commit of a line of history and the parent it is compared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub parent: String,
    pub title: String,
}

/// Where the commands that look back in time read a repository's versions.
pub trait History {
    /// The commits of `range` (`<from>..<to>`) on the line of first parents, oldest first.
    fn first_parents(&self, range: &str) -> Result<Vec<Commit>>;
    /// The full id of a revision.
    fn resolve(&self, revision: &str) -> Result<String>;
    /// The files of a commit or a tree.
    fn files(&self, revision: &str) -> Result<Box<dyn Files>>;
    /// The tree of merging `theirs` into `ours`, conflicts written into the files as git writes them.
    fn merged(&self, ours: &str, theirs: &str) -> Result<String>;
    /// The newest commits, up to `limit`, that changed `path`, starting from `HEAD`.
    fn changed(&self, path: &str, limit: usize) -> Result<Vec<String>>;
}

fn cat_file(root: &Path) -> Result<Child> {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context(tr!("git is not installed", "git no está instalado"))
}

/// One object of a `git cat-file --batch` answer, or `None` when the object is missing.
fn next_object(output: &mut impl BufRead) -> Result<Option<Vec<u8>>> {
    let mut header = String::new();
    if output.read_line(&mut header)? == 0 {
        bail!("git cat-file ended early");
    }
    let Some(size) = header.split_whitespace().nth(2).and_then(|size| size.parse::<usize>().ok()) else { return Ok(None) };
    let mut bytes = vec![0; size + 1];
    output.read_exact(&mut bytes)?;
    bytes.truncate(size);
    Ok(Some(bytes))
}

struct Reader {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// The digests of every object hashed so far and the contents of the small ones, by object id.
#[derive(Default)]
struct Objects {
    digests: HashMap<String, String>,
    contents: HashMap<String, Rc<Vec<u8>>>,
    kept: usize,
    reader: Option<Reader>,
}

impl Objects {
    fn keep(&mut self, object: &str, bytes: Vec<u8>) -> Rc<Vec<u8>> {
        if self.kept + bytes.len() > KEPT_BYTES {
            self.contents.clear();
            self.kept = 0;
        }
        self.kept += bytes.len();
        let bytes = Rc::new(bytes);
        self.contents.insert(object.to_owned(), bytes.clone());
        bytes
    }

    /// Hashes every object not hashed yet with one `git cat-file --batch`, its ids written from a
    /// thread of their own so that neither pipe waits for the other.
    fn hash(&mut self, root: &Path, wanted: &[&String]) -> Result<()> {
        let mut missing: Vec<String> = wanted.iter().filter(|object| !self.digests.contains_key(object.as_str())).map(|object| (*object).clone()).collect();
        missing.sort();
        missing.dedup();
        if missing.is_empty() {
            return Ok(());
        }
        let mut process = cat_file(root)?;
        let mut input = process.stdin.take().context("git cat-file has no input")?;
        let requests: String = missing.iter().map(|object| format!("{object}\n")).collect();
        let writer = std::thread::spawn(move || input.write_all(requests.as_bytes()));
        let mut output = BufReader::new(process.stdout.take().context("git cat-file has no output")?);
        let mut outcome = Ok(());
        for object in &missing {
            match next_object(&mut output) {
                Ok(Some(bytes)) => {
                    self.digests.insert(object.clone(), content_digest(&bytes));
                    if bytes.len() <= KEPT_FILE_BYTES {
                        self.keep(object, bytes);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    outcome = Err(error);
                    break;
                }
            }
        }
        drop(output);
        let _ = writer.join();
        let _ = process.kill();
        let _ = process.wait();
        outcome
    }

    fn bytes(&mut self, root: &Path, object: &str) -> Option<Rc<Vec<u8>>> {
        if let Some(found) = self.contents.get(object) {
            return Some(found.clone());
        }
        if self.reader.is_none() {
            let mut process = cat_file(root).ok()?;
            let input = process.stdin.take()?;
            let output = BufReader::new(process.stdout.take()?);
            self.reader = Some(Reader { process, input, output });
        }
        let reader = self.reader.as_mut()?;
        writeln!(reader.input, "{object}").ok()?;
        reader.input.flush().ok()?;
        let bytes = next_object(&mut reader.output).ok()??;
        Some(self.keep(object, bytes))
    }
}

/// The history of a clone, read through git.
pub struct Git {
    root: PathBuf,
    objects: Rc<RefCell<Objects>>,
}

impl Git {
    pub fn new(root: &Path) -> Git {
        Git { root: root.to_path_buf(), objects: Rc::new(RefCell::new(Objects::default())) }
    }

    fn git(&self, args: &[&str]) -> Result<Vec<u8>> {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .stderr(Stdio::piped())
            .output()
            .context(tr!("git is not installed", "git no está instalado"))?;
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            bail!("git {}: {}", args.join(" "), said.trim());
        }
        Ok(output.stdout)
    }
}

/// The files of one tree.
struct Tree {
    objects: Rc<RefCell<Objects>>,
    root: PathBuf,
    entries: HashMap<String, String>,
    paths: Vec<String>,
}

impl Files for Tree {
    fn paths(&self) -> Vec<String> {
        self.paths.clone()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let object = self.entries.get(path)?;
        self.objects.borrow_mut().bytes(&self.root, object).map(|bytes| bytes.as_ref().clone())
    }

    fn digest(&self, path: &str) -> Option<String> {
        let object = self.entries.get(path)?;
        if let Some(digest) = self.objects.borrow().digests.get(object) {
            return Some(digest.clone());
        }
        self.read(path).map(|bytes| content_digest(&bytes))
    }
}

impl History for Git {
    fn first_parents(&self, range: &str) -> Result<Vec<Commit>> {
        let listed = self.git(&["log", "--first-parent", "--reverse", "--format=%H%x00%P%x00%s", range, "--"])?;
        let mut commits = Vec::new();
        for line in String::from_utf8_lossy(&listed).lines() {
            let mut fields = line.splitn(3, '\0');
            let (Some(id), Some(parents), title) = (fields.next(), fields.next(), fields.next()) else { continue };
            let Some(parent) = parents.split_whitespace().next() else { continue };
            commits.push(Commit { id: id.to_owned(), parent: parent.to_owned(), title: title.unwrap_or_default().to_owned() });
        }
        Ok(commits)
    }

    fn resolve(&self, revision: &str) -> Result<String> {
        let resolved = self.git(&["rev-parse", "--verify", "--end-of-options", revision])?;
        Ok(String::from_utf8_lossy(&resolved).trim().to_owned())
    }

    fn files(&self, revision: &str) -> Result<Box<dyn Files>> {
        let listed = self.git(&["ls-tree", "-r", "-z", "--full-tree", revision])?;
        let mut entries = HashMap::new();
        for entry in listed.split(|byte| *byte == 0).filter(|entry| !entry.is_empty()) {
            let entry = String::from_utf8_lossy(entry);
            let Some((meta, path)) = entry.split_once('\t') else { continue };
            let fields: Vec<&str> = meta.split(' ').collect();
            if let [mode, "blob", object] = fields.as_slice()
                && REGULAR_FILES.contains(mode)
            {
                entries.insert(path.to_owned(), (*object).to_owned());
            }
        }
        let mut paths: Vec<String> = entries.keys().cloned().collect();
        paths.sort();
        let wanted: Vec<&String> = entries.values().collect();
        self.objects.borrow_mut().hash(&self.root, &wanted)?;
        Ok(Box::new(Tree { objects: self.objects.clone(), root: self.root.clone(), entries, paths }))
    }

    fn merged(&self, ours: &str, theirs: &str) -> Result<String> {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(["merge-tree", "--write-tree", "--no-messages", ours, theirs])
            .stderr(Stdio::null())
            .output()
            .context(tr!("git is not installed", "git no está instalado"))?;
        let tree = String::from_utf8_lossy(&output.stdout).lines().next().unwrap_or_default().trim().to_owned();
        if tree.is_empty() {
            bail!("git merge-tree could not merge {ours} and {theirs}");
        }
        Ok(tree)
    }

    fn changed(&self, path: &str, limit: usize) -> Result<Vec<String>> {
        let limit = format!("-n{limit}");
        let listed = self.git(&["log", &limit, "--format=%H", "HEAD", "--", path])?;
        Ok(String::from_utf8_lossy(&listed).lines().map(str::to_owned).collect())
    }
}
