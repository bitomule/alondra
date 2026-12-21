#![allow(dead_code)]

use std::ops::Deref;
use std::path::{Path, PathBuf};

/// Owns the entire temporary tree. The exposed child starts absent so fixtures can
/// exercise creation and missing-HOME behavior without detaching cleanup ownership.
#[derive(Debug)]
pub struct Directory {
    path: PathBuf,
    owner: Option<tempfile::TempDir>,
}

impl Directory {
    /// Makes the folder `name` inside it, with the folders above it.
    pub fn create_subdirectory(&self, name: &str) {
        std::fs::create_dir_all(self.join(name)).expect("create fixture subdirectory");
    }

    /// The spawning test owns cleanup while child processes retain this guard.
    pub fn for_process_fixture(path: &Path, token: &str) -> std::io::Result<Self> {
        use std::io::{Error, ErrorKind};
        let invalid = || Error::new(ErrorKind::InvalidInput, "invalid process fixture directory");
        if !path.is_absolute()
            || token.is_empty()
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(invalid());
        }
        let metadata = std::fs::symlink_metadata(path)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(invalid());
        }
        let canonical = path.canonicalize()?;
        let marker = canonical.join(".alondra-process-fixture");
        let metadata = std::fs::symlink_metadata(&marker)?;
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || std::fs::read(marker)? != format!("alondra-process-fixture:{token}\n").as_bytes()
        {
            return Err(invalid());
        }
        Ok(Self {
            path: canonical,
            owner: None,
        })
    }

    pub fn new() -> Self {
        let owner = tempfile::Builder::new()
            .prefix("at-")
            .tempdir()
            .expect("create test directory");
        let path = owner
            .path()
            .canonicalize()
            .expect("resolve test directory")
            .join("work");
        Self {
            path,
            owner: Some(owner),
        }
    }
}

impl Deref for Directory {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for Directory {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let Some(owner) = self.owner.take() else {
            return;
        };
        make_folders_writable(owner.path());
        if let Err(error) = owner.close() {
            if error.kind() == std::io::ErrorKind::NotFound {
                return;
            }
            if std::thread::panicking() {
                eprintln!(
                    "Failed to remove test directory {}: {error}",
                    self.path.display()
                );
            } else {
                panic!(
                    "Failed to remove test directory {}: {error}",
                    self.path.display()
                );
            }
        }
    }
}

/// Tests leave read-only folders behind (snapshots, fake caches); their files cannot be
/// unlinked until the folder holding them is writable again.
fn make_folders_writable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(metadata) = std::fs::symlink_metadata(path) else {
            return;
        };
        if !metadata.is_dir() {
            return;
        }
        let mode = metadata.permissions().mode();
        if mode & 0o700 != 0o700 {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o700));
        }
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            make_folders_writable(&entry.path());
        }
    }
}

pub struct Owned<T> {
    value: T,
    _directory: Directory,
}
impl<T> Owned<T> {
    pub fn new(value: T, directory: Directory) -> Self {
        Self {
            value,
            _directory: directory,
        }
    }
}
impl<T> Deref for Owned<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl AsRef<std::ffi::OsStr> for Directory {
    fn as_ref(&self) -> &std::ffi::OsStr {
        self.path.as_os_str()
    }
}

/// xcrun and the developer tools in /usr/bin (git, python3) cache a lookup for every new HOME and
/// rewrite that whole cache each time; `tools/test-tmpdir.sh` keeps it in the test's own TMPDIR.
/// A child started with an environment built from scratch keeps it there with this variable.
pub fn xcrun_cache() -> Option<(String, String)> {
    std::env::var("xcrun_db").ok().map(|path| ("xcrun_db".to_owned(), path))
}

/// HOME and the system PATH for a child whose environment is built from scratch, xcrun's cache
/// still in the test's TMPDIR.
pub fn fixture_environment(home: &Path) -> std::collections::BTreeMap<String, String> {
    let mut environment = std::collections::BTreeMap::from([
        ("HOME".to_owned(), home.display().to_string()),
        ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
    ]);
    environment.extend(xcrun_cache());
    environment
}

/// The longest temporary folder that leaves room for a socket deep inside a fixture.
#[cfg(unix)]
const SOCKET_ROOT_LIMIT: usize = 32;

#[cfg(unix)]
pub fn socket_root(temporary: &Path) -> PathBuf {
    match temporary.canonicalize() {
        Ok(root) if root.as_os_str().len() <= SOCKET_ROOT_LIMIT => root,
        _ => panic!(
            "{} cannot hold a host's socket: a unix socket path is capped at 104 bytes. Run the test through \
             Bazel, whose wrapper (tools/test-tmpdir.sh) gives it a short private folder in ALONDRA_SHORT_TMPDIR",
            temporary.display()
        ),
    }
}

/// The folder for fixtures that bind a socket: the short private one the test wrapper makes.
pub fn short_temporary() -> PathBuf {
    std::env::var_os("ALONDRA_SHORT_TMPDIR").or_else(|| std::env::var_os("TMPDIR")).map(PathBuf::from).unwrap_or_default()
}

#[cfg(unix)]
impl Directory {
    /// Keeps macOS socket names within sockaddr_un limits while retaining fixture cleanup. Under the
    /// test's own short folder, never a shared one: whatever removes it, also when the test was cut,
    /// ends the hosts running here, which end themselves once their lock is gone.
    pub fn for_unix_socket() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let root = socket_root(&short_temporary());
        let owner = tempfile::Builder::new()
            .prefix("as-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(root)
            .expect("create private socket fixture");
        let path = owner
            .path()
            .canonicalize()
            .expect("resolve socket fixture")
            .join("work");
        Self {
            path,
            owner: Some(owner),
        }
    }
}

/// One component of the repository, as its `boundary.toml` declares it.
pub struct Boundary {
    pub id: String,
    pub owns: Vec<String>,
    pub depends_on: Vec<String>,
}

/// The strings of the array that `key = [` opens in a boundary file.
fn boundary_list(text: &str, key: &str) -> Vec<String> {
    let opening = format!("\n{key} = [");
    let Some(start) = text.find(&opening) else { return Vec::new() };
    let rest = &text[start + opening.len()..];
    let list = &rest[..rest.find(']').unwrap_or(rest.len())];
    list.split('"').skip(1).step_by(2).map(str::to_owned).collect()
}

/// Every component of the repository, read from the `boundary.toml` of each folder of `specs/` in
/// the test's runfiles.
pub fn boundaries() -> Vec<Boundary> {
    let root = PathBuf::from(std::env::var("TEST_SRCDIR").expect("run it with bazel test")).join(std::env::var("TEST_WORKSPACE").unwrap_or_else(|_| "_main".into()));
    let mut found = Vec::new();
    for folder in std::fs::read_dir(root.join("specs")).expect("the specs folder is in the runfiles").flatten() {
        let Ok(text) = std::fs::read_to_string(folder.path().join("boundary.toml")) else { continue };
        let text = format!("\n{text}");
        let id = folder.file_name().to_string_lossy().into_owned();
        found.push(Boundary { id, owns: boundary_list(&text, "owns"), depends_on: boundary_list(&text, "depends_on") });
    }
    assert!(found.len() > 1, "the boundaries of the components are not in the runfiles");
    found
}

/// The module a `use` path names after the crate it starts in, for every path in `source` that
/// starts with `crate::` or the name of a workspace crate (`alondra_…::`), with the folder of the
/// crate it is in (`crates/<folder>`). A path into a crate's root (an item it re-exports) names no
/// module and is left out.
fn reached_modules<'a>(source: &'a str, own_folder: &str) -> Vec<(String, &'a str)> {
    let mut found = Vec::new();
    let bytes = source.as_bytes();
    let mut at = 0;
    while at < source.len() {
        let starts_word = at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        let rest = &source[at..];
        let prefix = if !starts_word {
            None
        } else if rest.starts_with("crate::") {
            Some((own_folder.to_owned(), "crate::".len()))
        } else if rest.starts_with("alondra_") {
            let name_length = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
            rest[name_length..].starts_with("::").then(|| (rest["alondra_".len()..name_length].replace('_', "-"), name_length + 2))
        } else {
            None
        };
        let Some((folder, length)) = prefix else {
            at += 1;
            continue;
        };
        let after = &rest[length..];
        let items: Vec<&str> = match after.strip_prefix('{') {
            Some(group) => {
                let mut depth = 0;
                let mut starts = vec![0];
                for (index, character) in group.char_indices() {
                    match character {
                        '{' => depth += 1,
                        '}' if depth == 0 => break,
                        '}' => depth -= 1,
                        ',' if depth == 0 => starts.push(index + 1),
                        _ => {}
                    }
                }
                starts.iter().map(|start| group[*start..].trim_start()).collect()
            }
            None => vec![after],
        };
        for item in items {
            let module = &item[..item.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(item.len())];
            if module.starts_with(|c: char| c.is_ascii_lowercase()) && module != "self" {
                found.push((folder.clone(), module));
            }
        }
        at += length;
    }
    found
}

/// Panics unless the component `component` reaches, from `sources` (the text of its files in the
/// crate of `own_folder`), no file that another component owns without declaring it in `depends_on`.
/// A module is the file of that name in the `src` of its crate; the owners of a file are the
/// components whose `owns` match it, and a file nobody lists (the rest of the repository) binds no
/// one. `matches` is the engine's own path pattern matching.
pub fn assert_reaches_only_declared_components(component: &str, own_folder: &str, sources: &[&str], matches: fn(&str, &str) -> bool) {
    let all = boundaries();
    let own = all.iter().find(|boundary| boundary.id == component).expect("the component has a boundary");
    for source in sources {
        for (folder, module) in reached_modules(source, own_folder) {
            for path in [format!("crates/{folder}/src/{module}.rs"), format!("crates/{folder}/src/{module}/mod.rs")] {
                for owner in all.iter().filter(|boundary| boundary.owns.iter().any(|pattern| matches(pattern, &path))) {
                    assert!(
                        owner.id == own.id || own.depends_on.contains(&owner.id),
                        "{path} belongs to {}, which the boundary of {component} does not declare",
                        owner.id
                    );
                }
            }
        }
    }
}
