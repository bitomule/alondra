//! How this Mac reaches Claude Code, Codex and Antigravity to update them: how each was installed,
//! the one command that updates it, its bounded run and who else is using it.
// implements: program-updates
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use alondra_foundation::outside::Command;

pub use alondra_foundation::program::{Arch, Channel, Install, Program, Ran};

pub const UPDATE_TIMEOUT: Duration = Duration::from_secs(20 * 60);
pub const VERSION_TIMEOUT: Duration = Duration::from_secs(20);
const PROCESSES_TIMEOUT: Duration = Duration::from_secs(10);

fn npm_package(program: Program) -> Option<&'static str> {
    match program {
        Program::ClaudeCode => Some("/node_modules/@anthropic-ai/claude-code"),
        Program::Codex => Some("/node_modules/@openai/codex"),
        Program::Antigravity => None,
    }
}

fn is_cask_of(program: Program, name: &str) -> bool {
    match program {
        Program::ClaudeCode => matches!(name, "claude-code" | "claude-code@latest"),
        Program::Codex => name == "codex",
        Program::Antigravity => name == "antigravity-cli",
    }
}

fn is_script(file: &Path) -> bool {
    let mut start = [0; 2];
    std::fs::File::open(file).and_then(|mut file| file.read_exact(&mut start)).is_ok() && start == *b"#!"
}

/// What kind of install `real`, the file the program on the PATH ends up at, belongs to.
pub fn detect(program: Program, real: &Path) -> Install {
    let text = real.to_string_lossy();
    if npm_package(program).is_some_and(|package| text.contains(&format!("{package}/"))) {
        return Install::Npm;
    }
    if let Some((prefix, rest)) = text.split_once("/Caskroom/")
        && let Some(name) = rest.split('/').next().filter(|name| is_cask_of(program, name))
    {
        return Install::Cask { name: name.to_owned(), brew: Path::new(prefix).join("bin/brew") };
    }
    let own = match program {
        Program::ClaudeCode => text.contains("/.local/share/claude/versions/"),
        Program::Codex => text.contains("/packages/standalone/releases/"),
        Program::Antigravity => text.ends_with("/.local/bin/agy") && !is_script(real),
    };
    if own { Install::Own } else { Install::Unknown }
}

/// The program found on the PATH.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub program: Program,
    pub launcher: PathBuf,
    pub real: PathBuf,
    pub install: Install,
}

pub fn find(host: &(impl Host + ?Sized), program: Program) -> Option<Found> {
    let launcher = host.launcher(program)?;
    let real = std::fs::canonicalize(&launcher).unwrap_or_else(|_| launcher.clone());
    let install = detect(program, &real);
    Some(Found { program, launcher, real, install })
}

/// Claude Code follows the channel of its cask, or the one its settings name.
pub fn channel(host: &(impl Host + ?Sized), found: &Found) -> Channel {
    if found.program != Program::ClaudeCode {
        return Channel::Latest;
    }
    let stable = match &found.install {
        Install::Cask { name, .. } => name == "claude-code",
        _ => host.claude_settings()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .is_some_and(|settings| settings["autoUpdatesChannel"] == "stable"),
    };
    if stable { Channel::Stable } else { Channel::Latest }
}

pub fn arch() -> Arch {
    if cfg!(target_arch = "aarch64") { Arch::AppleSilicon } else { Arch::Intel }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// The closed list of what updates a program; none for an install Alondra does not know.
pub fn update_command(found: &Found) -> Option<UpdateCommand> {
    let (program, args) = match &found.install {
        Install::Own | Install::Npm => (found.launcher.clone(), vec!["update"]),
        Install::Cask { name, brew } => (brew.clone(), vec!["upgrade", "--cask", name.as_str()]),
        Install::Unknown => return None,
    };
    Some(UpdateCommand { program, args: args.into_iter().map(str::to_owned).collect() })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub path: PathBuf,
}

pub trait Host {
    /// Where the PATH finds the program.
    fn launcher(&self, program: Program) -> Option<PathBuf>;
    /// What `--version` prints, when it answers in time and ends well.
    fn version(&self, launcher: &Path) -> Option<String>;
    /// Runs the updater for at most [`UPDATE_TIMEOUT`], telling its process as soon as it exists.
    /// Its output goes to `log`, so it outlives this process.
    fn update(&self, command: &UpdateCommand, log: &Path, started: &mut dyn FnMut(u32)) -> Ran;
    /// Every process of the Mac; none when that cannot be told.
    fn processes(&self) -> Option<Vec<Process>>;
    /// When the process with this number started; none when there is no such process of the user.
    fn born(&self, pid: u32) -> Option<u64>;
    fn claude_settings(&self) -> Option<String>;
}

fn runs(found: &Found, path: &Path) -> bool {
    if path == found.real || path == Path::new(found.program.command()) {
        return true;
    }
    match &found.install {
        Install::Cask { name, brew } => brew.ancestors().nth(2)
            .is_some_and(|prefix| path.starts_with(prefix.join("Caskroom").join(name))),
        Install::Npm => npm_package(found.program).is_some_and(|package| path.to_string_lossy().contains(package)),
        Install::Own | Install::Unknown => false,
    }
}

fn with_descendants(processes: &[Process], roots: &[u32]) -> BTreeSet<u32> {
    let mut all: BTreeSet<u32> = roots.iter().copied().collect();
    loop {
        let before = all.len();
        all.extend(processes.iter().filter(|process| all.contains(&process.parent)).map(|process| process.pid).collect::<Vec<_>>());
        if all.len() == before {
            return all;
        }
    }
}

/// Whether a process other than `ours` and what they started runs the program. When that cannot be
/// told, it is in use.
pub fn used_by_another(host: &(impl Host + ?Sized), found: &Found, ours: &[u32]) -> bool {
    let Some(processes) = host.processes() else { return true };
    let ours = with_descendants(&processes, ours);
    processes.iter().any(|process| !ours.contains(&process.pid) && runs(found, &process.path))
}

pub fn find_on_path(path: &str, name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    path.split(':').filter(|folder| Path::new(folder).is_absolute())
        .map(|folder| Path::new(folder).join(name))
        .find(|candidate| std::fs::metadata(candidate).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0))
}

/// Waits for `child` until `timeout`, and ends it when it takes longer.
fn wait(child: &mut std::process::Child, timeout: Duration) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => return None,
        }
    }
}

/// The output of `command`, or `None` when it did not run or did not finish in `timeout`.
pub fn run(mut command: Command, timeout: Duration) -> Option<(bool, String)> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let readers: Vec<_> = [child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)]
        .into_iter().flatten()
        .map(|mut stream| std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stream.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        }))
        .collect();
    let Some(status) = wait(&mut child, timeout) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let text: String = readers.into_iter().filter_map(|reader| reader.join().ok()).collect();
    Some((status.success(), text))
}

/// Runs an updater in a process group of its own with its output in `log`; past `timeout` the whole
/// group, all of it started here, is ended.
pub fn run_updater(mut command: Command, log: &Path, timeout: Duration, started: &mut dyn FnMut(u32)) -> Ran {
    let files = std::fs::File::create(log).and_then(|file| Ok((file.try_clone()?, file)));
    let (out, err) = match files {
        Ok(files) => files,
        Err(error) => return Ran::Failed(error.to_string()),
    };
    let mut child = match command.stdin(Stdio::null()).stdout(out).stderr(err).process_group(0).spawn() {
        Ok(child) => child,
        Err(error) => return Ran::Failed(error.to_string()),
    };
    started(child.id());
    let Some(status) = wait(&mut child, timeout) else {
        if let Ok(group) = i32::try_from(child.id()) {
            // SAFETY: `kill` takes no pointers; the group is the one created for this child, which
            // is not reaped yet, so its id cannot name another.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        let _ = child.wait();
        return Ran::TimedOut;
    };
    if status.success() {
        return Ran::Succeeded;
    }
    Ran::Failed(std::fs::read(log).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default())
}

/// The full path of the program of `pid`, which `ps` shortens to the name it was started with.
#[cfg(target_os = "macos")]
fn executable_of(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let pid = i32::try_from(pid).ok()?;
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is valid for the length given.
    let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    buffer.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(PathBuf::from(std::ffi::OsString::from_vec(buffer)))
}

#[cfg(not(target_os = "macos"))]
fn executable_of(_: u32) -> Option<PathBuf> {
    None
}

/// The processes `ps -axo pid=,ppid=,comm=` lists.
fn listed(ps: &str) -> Vec<Process> {
    ps.lines().filter_map(|line| {
        let (pid, rest) = line.trim_start().split_once(char::is_whitespace)?;
        let (parent, command) = rest.trim_start().split_once(char::is_whitespace)?;
        Some(Process { pid: pid.parse().ok()?, parent: parent.parse().ok()?, path: PathBuf::from(command.trim()) })
    }).collect()
}

/// The real thing: the programs found on a PATH, run with the environment given (cleared to it) or
/// the caller's own.
pub struct ProcessHost {
    pub environment: Option<Vec<(String, String)>>,
}

impl ProcessHost {
    fn variable(&self, name: &str) -> Option<String> {
        match &self.environment {
            Some(environment) => environment.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone()),
            None => std::env::var(name).ok(),
        }
    }

    fn command(&self, program: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command.args(args);
        if let Some(environment) = &self.environment {
            command.env_clear().envs(environment.iter().map(|(key, value)| (key, value)));
        }
        command
    }
}

impl Host for ProcessHost {
    fn launcher(&self, program: Program) -> Option<PathBuf> {
        find_on_path(&self.variable("PATH").unwrap_or_default(), program.command())
    }

    fn version(&self, launcher: &Path) -> Option<String> {
        run(self.command(launcher, &["--version"]), VERSION_TIMEOUT).and_then(|(ok, text)| ok.then_some(text))
    }

    fn update(&self, command: &UpdateCommand, log: &Path, started: &mut dyn FnMut(u32)) -> Ran {
        let args: Vec<&str> = command.args.iter().map(String::as_str).collect();
        run_updater(self.command(&command.program, &args), log, UPDATE_TIMEOUT, started)
    }

    fn processes(&self) -> Option<Vec<Process>> {
        let mut command = Command::new("/bin/ps");
        command.args(["-axo", "pid=,ppid=,comm="]);
        let (true, ps) = run(command, PROCESSES_TIMEOUT)? else { return None };
        let mut processes = listed(&ps);
        for process in &mut processes {
            if let Some(path) = executable_of(process.pid) {
                process.path = path;
            }
        }
        Some(processes)
    }

    fn born(&self, pid: u32) -> Option<u64> {
        let pid = i32::try_from(pid).ok().filter(|pid| *pid > 0)?;
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: the buffer is exactly the size given.
        let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
        // SAFETY: a full read filled every field.
        (read == size).then(|| unsafe { info.assume_init() })
            .filter(|info| info.pbi_status != libc::SZOMB)
            .map(|info| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
    }

    fn claude_settings(&self) -> Option<String> {
        let folder = self.variable("CLAUDE_CONFIG_DIR").map(PathBuf::from)
            .or_else(|| self.variable("HOME").map(|home| Path::new(&home).join(".claude")))?;
        std::fs::read_to_string(folder.join("settings.json")).ok()
    }
}

#[cfg(test)]
#[path = "program_update_tests.rs"]
mod tests;
