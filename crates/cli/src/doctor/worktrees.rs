use std::path::{Path, PathBuf};

use alondra_core::options::{OptionsFile, WorktreesRoot};
use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::system::{Memory, System};
use super::ui::{Cancelled, Ui};
use super::{Env, Fix, Group, Outcome, Status};

const NAME: &str = "AlondraWorktrees";
const MOUNT: &str = "/Volumes/AlondraWorktrees";
const FOLDER: &str = "worktrees";
const DISKUTIL: &str = "/usr/sbin/diskutil";
const MDUTIL: &str = "/usr/bin/mdutil";
const TMUTIL: &str = "/usr/bin/tmutil";

/// A program doctor runs about the volume, always as the signed-in account. With `plist`, its
/// property list comes back as JSON.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub program: &'static str,
    pub args: Vec<String>,
    pub plist: bool,
}

impl Command {
    pub fn new(program: &'static str, args: &[&str]) -> Self {
        Self { program, args: args.iter().map(|arg| (*arg).into()).collect(), plist: false }
    }

    pub fn plist(program: &'static str, args: &[&str]) -> Self {
        Self { plist: true, ..Self::new(program, args) }
    }

    pub fn mutates(&self) -> bool {
        let first = self.args.first().map(String::as_str);
        match self.program {
            DISKUTIL => first == Some("mount") || self.args.get(1).is_some_and(|arg| arg == "addVolume"),
            MDUTIL => first == Some("-i"),
            TMUTIL => first == Some("addexclusion"),
            _ => true,
        }
    }

    pub fn is_inventory(&self) -> bool {
        self.program == DISKUTIL && self.args.first().is_some_and(|arg| arg == "apfs") && self.args.get(1).is_some_and(|arg| arg == "list")
    }

    fn shown(&self) -> String {
        std::iter::once(self.program).chain(self.args.iter().map(String::as_str)).map(quoted).collect::<Vec<_>>().join(" ")
    }
}

fn quoted(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) {
        word.into()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

pub struct Output {
    pub success: bool,
    pub text: String,
}

fn run(sys: &dyn System, command: Command) -> Result<String> {
    let output = sys.worktree_command(&command)?;
    if !output.success {
        let command = command.shown();
        bail!(trf!("Command failed: {command}", "La orden falló: {command}"));
    }
    Ok(output.text)
}

fn plist(sys: &dyn System, program: &'static str, args: &[&str]) -> Result<Value> {
    Ok(serde_json::from_str(&run(sys, Command::plist(program, args))?)?)
}

fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str).filter(|text| !text.is_empty())
}

struct Volume {
    id: String,
    name: String,
    mount: Option<PathBuf>,
}

impl Volume {
    /// Whether this is the folder doctor sets up on its own volume. Any other folder is the user's:
    /// doctor reports it and never changes its volume.
    fn holds_our_folder(&self, folder: &Path) -> bool {
        self.name.eq_ignore_ascii_case(NAME)
            && match &self.mount {
                Some(mount) => mount.join(FOLDER) == folder,
                None => folder.file_name().is_some_and(|name| name == FOLDER),
            }
    }
}

fn volume(sys: &dyn System, id: &str) -> Result<Volume> {
    let info = plist(sys, DISKUTIL, &["info", "-plist", id])?;
    Ok(Volume {
        id: text(&info, "VolumeUUID").context("diskutil: VolumeUUID")?.into(),
        name: text(&info, "VolumeName").unwrap_or_default().into(),
        mount: text(&info, "MountPoint").map(PathBuf::from),
    })
}

/// The identity of the volume called `AlondraWorktrees`, mounted or not.
fn existing(sys: &dyn System) -> Result<Option<String>> {
    let inventory = plist(sys, DISKUTIL, &["apfs", "list", "-plist"])?;
    let containers = inventory.get("Containers").and_then(Value::as_array).context("diskutil: Containers")?;
    Ok(containers
        .iter()
        .filter_map(|container| container.get("Volumes").and_then(Value::as_array))
        .flatten()
        .find(|volume| text(volume, "Name").is_some_and(|name| name.eq_ignore_ascii_case(NAME)))
        .and_then(|volume| text(volume, "APFSVolumeUUID"))
        .map(str::to_owned))
}

fn container(sys: &dyn System) -> Result<String> {
    let info = plist(sys, DISKUTIL, &["info", "-plist", "/System/Volumes/Data"])?;
    Ok(text(&info, "APFSContainerReference").context("diskutil: APFSContainerReference")?.into())
}

fn excluded(sys: &dyn System, folder: &str) -> Option<bool> {
    let result = plist(sys, TMUTIL, &["isexcluded", "-X", folder]).ok()?;
    match result.as_array()?.first()?.get("IsExcluded")? {
        Value::Bool(value) => Some(*value),
        Value::Number(value) => value.as_u64().map(|n| n != 0),
        _ => None,
    }
}

fn options(sys: &dyn System) -> Result<OptionsFile> {
    OptionsFile::parse(sys.options_text().as_deref().unwrap_or("")).map_err(anyhow::Error::msg)
}

pub fn check(env: &Env) -> Option<Outcome> {
    let mut outcome = Outcome {
        id: "worktrees",
        name: tr!("Worktrees folder", "Carpeta de worktrees"),
        group: Group::Service,
        status: Status::Pass,
        detail: String::new(),
        fix: None,
    };
    match options(env.sys) {
        Err(error) => {
            outcome.status = Status::Fail;
            outcome.detail = error.to_string();
        }
        Ok(OptionsFile { worktrees_root: Some(root), .. }) => check_folder(env.sys, &root, &mut outcome),
        Ok(_) => {
            outcome.detail = tr!("New worktrees: <repo>/.claude/worktrees (system disk)", "Worktrees nuevos: <repo>/.claude/worktrees (disco del sistema)").into();
            match existing(env.sys) {
                Ok(Some(_)) => {
                    outcome.status = Status::Warn;
                    outcome.fix = Some(Fix::Worktrees);
                    outcome.detail.push_str(tr!(" · the AlondraWorktrees volume exists and is not used yet", " · el volumen AlondraWorktrees existe y aún no se usa"));
                }
                Ok(None) if !env.sys.memory().worktrees_on_system_disk => {
                    outcome.status = Status::Warn;
                    outcome.fix = Some(Fix::Worktrees);
                }
                _ => {}
            }
        }
    }
    Some(outcome)
}

fn check_folder(sys: &dyn System, root: &WorktreesRoot, outcome: &mut Outcome) {
    let path = root.path.display();
    let found = volume(sys, &root.volume_id).ok();
    let ours = found.as_ref().is_some_and(|volume| volume.holds_our_folder(&root.path));
    if ours {
        outcome.fix = Some(Fix::Worktrees);
    }
    let Some(mount) = found.and_then(|volume| volume.mount).filter(|mount| root.path.starts_with(mount)) else {
        outcome.status = Status::Warn;
        outcome.detail = trf!("New worktrees: {path} · its volume is not mounted", "Worktrees nuevos: {path} · su volumen no está montado");
        return;
    };
    let folder = root.path.to_string_lossy();
    let excluded = excluded(sys, &folder);
    let backup = match excluded {
        Some(true) => tr!("excluded from Time Machine", "excluido de Time Machine"),
        Some(false) => tr!("included in Time Machine", "incluido en Time Machine"),
        None => tr!("Time Machine status unavailable", "estado de Time Machine no disponible"),
    };
    if ours && excluded != Some(true) {
        outcome.status = Status::Warn;
    }
    // mdutil only reports its state as prose: it is shown, never read.
    let spotlight = run(sys, Command::new(MDUTIL, &["-s", &mount.to_string_lossy()]))
        .map(|status| status.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().to_owned())
        .unwrap_or_else(|_| tr!("status unavailable", "estado no disponible").into());
    outcome.detail = trf!(
        "New worktrees: {path} · mounted · {backup} · Spotlight: {spotlight}",
        "Worktrees nuevos: {path} · montado · {backup} · Spotlight: {spotlight}"
    );
}

fn creation(container: &str) -> Command {
    Command::new(DISKUTIL, &["apfs", "addVolume", container, "APFS", NAME])
}

/// What an administrator runs so that an account without those rights can use the volume.
fn for_administrator(container: Option<&str>) -> Vec<String> {
    let folder = format!("{MOUNT}/{FOLDER}");
    // SAFETY: getuid has no preconditions and cannot fail.
    let user = unsafe { libc::getuid() };
    container
        .map(|container| format!("sudo {}", creation(container).shown()))
        .into_iter()
        .chain([format!("sudo mkdir -p {folder}"), format!("sudo chown {user} {folder}"), format!("sudo {MDUTIL} -i off {MOUNT}")])
        .collect()
}

fn ask_administrator(ui: &mut dyn Ui, what: &str, commands: Vec<String>) {
    let mut lines = vec![what.to_owned(), tr!("Ask an administrator to run:", "Pide a un administrador que ejecute:").into()];
    lines.extend(commands);
    lines.push(tr!("Then run: alondra doctor --fix", "Después ejecuta: alondra doctor --fix").into());
    ui.note(&lines);
}

/// Without a person to see what happens, doctor only writes what it would run.
fn preview(sys: &dyn System, ui: &mut dyn Ui, volume_id: Option<&str>) -> Result<()> {
    let folder = format!("{MOUNT}/{FOLDER}");
    let mut lines = vec![tr!("To set up the worktree volume, run:", "Para preparar el volumen de worktrees, ejecuta:").to_owned()];
    let container = match volume_id {
        Some(id) => {
            lines.push(Command::new(DISKUTIL, &["mount", id]).shown());
            None
        }
        None => {
            let container = container(sys)?;
            lines.push(creation(&container).shown());
            Some(container)
        }
    };
    lines.push(format!("mkdir -p {folder}"));
    lines.push(Command::new(TMUTIL, &["addexclusion", &folder]).shown());
    lines.push(Command::new(MDUTIL, &["-i", "off", MOUNT]).shown());
    lines.push(format!("alondra config set worktrees_root {folder}"));
    lines.push(tr!("On an account without administrator rights, an administrator first runs:", "En una cuenta sin permisos de administrador, antes un administrador ejecuta:").into());
    lines.extend(for_administrator(container.as_deref()));
    ui.note(&lines);
    Ok(())
}

/// Makes the volume the place for new worktrees. Safe to repeat: it mounts, creates and excludes
/// only what is missing.
fn adopt(sys: &dyn System, ui: &mut dyn Ui, id: &str) -> Result<()> {
    let mut found = volume(sys, id)?;
    if found.mount.is_none() {
        let mount = Command::new(DISKUTIL, &["mount", id]);
        if run(sys, mount.clone()).is_err() {
            ask_administrator(ui, tr!("This account cannot mount the volume.", "Esta cuenta no puede montar el volumen."), vec![format!("sudo {}", mount.shown())]);
            bail!(tr!("The worktree volume is not mounted.", "El volumen de worktrees no está montado."));
        }
        found = volume(sys, id)?;
    }
    let mount = found.mount.context(tr!("The worktree volume is not mounted.", "El volumen de worktrees no está montado."))?;
    let folder = mount.join(FOLDER);
    if sys.make_worktrees_dir(&folder).is_err() {
        ask_administrator(ui, tr!("This account cannot write to the volume.", "Esta cuenta no puede escribir en el volumen."), for_administrator(None));
        bail!(tr!("The worktree folder could not be created.", "No se ha podido crear la carpeta de worktrees."));
    }
    sys.set_worktrees(&WorktreesRoot { path: folder.clone(), volume_id: found.id })?;
    let folder = folder.to_string_lossy();
    if excluded(sys, &folder) != Some(true) {
        let exclude = Command::new(TMUTIL, &["addexclusion", &folder]);
        if run(sys, exclude.clone()).is_err() {
            let command = exclude.shown();
            ui.note(&[trf!("Time Machine still backs up the folder. Run: {command}", "Time Machine sigue copiando la carpeta. Ejecuta: {command}")]);
        }
    }
    let index = Command::new(MDUTIL, &["-i", "off", &mount.to_string_lossy()]);
    if run(sys, index.clone()).is_err() {
        ask_administrator(ui, tr!("Spotlight still indexes the volume.", "Spotlight sigue indexando el volumen."), vec![format!("sudo {}", index.shown())]);
    }
    Ok(())
}

fn create(sys: &dyn System, ui: &mut dyn Ui) -> Result<()> {
    let container = container(sys)?;
    // A failed command can still leave the volume behind, so what exists decides what comes next.
    let failed = run(sys, creation(&container)).err();
    match existing(sys)? {
        Some(id) => adopt(sys, ui, &id),
        None => {
            ask_administrator(ui, tr!("This account cannot create the volume.", "Esta cuenta no puede crear el volumen."), for_administrator(Some(&container)));
            Err(failed.unwrap_or_else(|| anyhow::anyhow!(tr!("The volume was not created.", "El volumen no se ha creado."))))
        }
    }
}

fn keep_system_disk(sys: &dyn System) -> Result<()> {
    sys.remember(&Memory { worktrees_on_system_disk: true, ..sys.memory() });
    if !sys.memory().worktrees_on_system_disk {
        bail!(tr!("Could not save the worktree choice.", "No se ha podido guardar la elección de worktrees."));
    }
    Ok(())
}

pub fn repair(env: &Env, ui: &mut dyn Ui) -> Result<bool, Cancelled> {
    let sys = env.sys;
    let Ok(options) = options(sys) else { return Ok(false) };
    let interactive = !env.yes && ui.has_person();
    let id = match options.worktrees_root {
        Some(root) => match volume(sys, &root.volume_id) {
            Ok(volume) if volume.holds_our_folder(&root.path) => Some(volume.id),
            _ => return Ok(false),
        },
        None => match existing(sys) {
            Ok(Some(id)) => Some(id),
            Ok(None) if !sys.memory().worktrees_on_system_disk => None,
            _ => return Ok(false),
        },
    };
    let result = match id {
        _ if !interactive => {
            let result = preview(sys, ui, id.as_deref());
            if let Err(error) = result {
                ui.note(&[error.to_string()]);
            }
            return Ok(false);
        }
        Some(id) => adopt(sys, ui, &id),
        None => {
            ui.note(&[
                tr!("A separate APFS volume shares the system disk's free space.", "Un volumen APFS aparte comparte el espacio libre del disco del sistema.")
                    .into(),
                tr!("No quota or password. Excluded from Time Machine and Spotlight.", "Sin cuota ni contraseña. Se excluye de Time Machine y Spotlight.").into(),
                tr!("Existing worktrees stay where they are.", "Los worktrees existentes se quedan donde están.").into(),
            ]);
            let choices = vec![
                tr!("Create a dedicated volume", "Crear un volumen propio").into(),
                tr!("Keep using the system disk", "Seguir en el disco del sistema").into(),
            ];
            match ui.select(tr!("Worktrees folder", "Carpeta de worktrees"), &choices)? {
                Some(0) => create(sys, ui),
                Some(1) => keep_system_disk(sys),
                _ => return Ok(false),
            }
        }
    };
    if let Err(error) = result {
        ui.note(&[error.to_string()]);
        return Ok(false);
    }
    Ok(true)
}
