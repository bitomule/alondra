// implements: worktree-volume
use std::path::{Path, PathBuf};

use alondra_core::options::{OptionsFile, WorktreesRoot};
pub use alondra_core::worktree_volume::{Command, Output};
use alondra_core::worktree_volume::{self as volumes, Blocked, FOLDER, DISKUTIL, MDUTIL, MOUNT, Failed, Runner, Settings, TMUTIL, Unresolved, Volume};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;

use super::system::{Memory, System};
use super::ui::{Cancelled, Ui};
use super::{Env, Fix, Group, Outcome, Status};

/// Lets the shared volume code run its programs through doctor's `System`.
struct Through<'a>(&'a dyn System);

impl Runner for Through<'_> {
    fn run(&self, command: &Command) -> Result<Output, String> {
        self.0.worktree_command(command).map_err(|error| error.to_string())
    }
}

impl Settings for Through<'_> {
    fn make_folder(&self, path: &Path) -> Result<(), String> {
        self.0.make_worktrees_dir(path).map_err(|error| error.to_string())
    }

    fn set_root(&self, root: &WorktreesRoot) -> Result<(), String> {
        self.0.set_worktrees(root).map_err(|error| error.to_string())
    }
}

fn failure(failed: Failed) -> anyhow::Error {
    match failed {
        Failed::Command(command) => {
            let command = command.shown();
            anyhow!(trf!("Command failed: {command}", "La orden falló: {command}"))
        }
        Failed::Unreadable(what) => anyhow!(what),
    }
}

fn run(sys: &dyn System, command: Command) -> Result<String> {
    volumes::run(&Through(sys), command).map_err(failure)
}

fn volume(sys: &dyn System, id: &str) -> Result<Volume> {
    volumes::volume(&Through(sys), id).map_err(failure)
}

fn existing(sys: &dyn System) -> Result<Option<String>> {
    volumes::existing(&Through(sys)).map_err(failure)
}

fn container(sys: &dyn System) -> Result<String> {
    volumes::container(&Through(sys)).map_err(failure)
}

fn excluded(sys: &dyn System, folder: &str) -> Option<bool> {
    volumes::excluded(&Through(sys), folder)
}

fn options(sys: &dyn System) -> Result<OptionsFile> {
    OptionsFile::parse(sys.options_text().as_deref().unwrap_or("")).map_err(anyhow::Error::msg)
}

/// The worktrees no task recorded, as the daemon's last sweep found them: Alondra never removes
/// them, so the user decides.
pub fn unrecorded_check(worktrees: &[PathBuf]) -> Option<Outcome> {
    if worktrees.is_empty() {
        return None;
    }
    let n = worktrees.len();
    let list = worktrees.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ");
    Some(Outcome {
        id: "worktrees.unrecorded",
        name: tr!("Worktrees no task recorded", "Worktrees que ninguna tarea registró"),
        group: Group::Service,
        status: Status::Warn,
        detail: trf!("{n} that Alondra never removes: {list}", "{n} que Alondra nunca borra: {list}"),
        fix: Some(Fix::Manual(tr!("remove each one you no longer need with git worktree remove <path>",
            "borra los que ya no necesites con git worktree remove <ruta>").into())),
    })
}

pub fn unrecorded(env: &Env) -> Option<Outcome> {
    unrecorded_check(&alondra_core::unrecorded_worktrees::read(&env.sys.home()))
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
    if ours {
        outcome.detail.push_str(tr!(" · configured automatically", " · configurado automáticamente"));
    }
}

/// Fails for every open task whose worktree, its own or a subagent's, is not in the worktrees folder.
pub fn check_outside(env: &Env) -> Option<Outcome> {
    let root = options(env.sys).ok()?.worktrees_root?;
    let health = env.sys.health().ok()?;
    let outside: Vec<String> = health.get("open_worktrees").and_then(Value::as_array)?.iter()
        .flat_map(|task| {
            let title = task.get("title").and_then(Value::as_str).unwrap_or_default();
            task.get("worktrees").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
                .filter(|folder| !Path::new(folder).starts_with(&root.path))
                .map(move |folder| format!("{title}: {folder}"))
        })
        .collect();
    let folder = root.path.display();
    let (status, detail) = if outside.is_empty() {
        (Status::Pass, trf!("Every open task's worktree is in {folder}", "El worktree de cada tarea abierta está en {folder}"))
    } else {
        let list = outside.join(" · ");
        (Status::Fail, trf!("Not in {folder}: {list}", "Fuera de {folder}: {list}"))
    };
    Some(Outcome { id: "worktrees.outside", name: tr!("Worktrees outside their folder", "Worktrees fuera de su carpeta"), group: Group::Service, status, detail, fix: None })
}

use volumes::creation;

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
    match volumes::adopt(&Through(sys), &Through(sys), id) {
        Ok(adopted) => {
            for step in adopted.unresolved {
                match step {
                    Unresolved::TimeMachine(exclude) => {
                        let command = exclude.shown();
                        ui.note(&[trf!("Time Machine still backs up the folder. Run: {command}", "Time Machine sigue copiando la carpeta. Ejecuta: {command}")]);
                    }
                    Unresolved::Spotlight(index) => {
                        ask_administrator(ui, tr!("Spotlight still indexes the volume.", "Spotlight sigue indexando el volumen."), vec![format!("sudo {}", index.shown())]);
                    }
                }
            }
            Ok(())
        }
        Err(Blocked::Mount(mount)) => {
            ask_administrator(ui, tr!("This account cannot mount the volume.", "Esta cuenta no puede montar el volumen."), vec![format!("sudo {}", mount.shown())]);
            bail!(tr!("The worktree volume is not mounted.", "El volumen de worktrees no está montado."))
        }
        Err(Blocked::Folder) => {
            ask_administrator(ui, tr!("This account cannot write to the volume.", "Esta cuenta no puede escribir en el volumen."), for_administrator(None));
            bail!(tr!("The worktree folder could not be created.", "No se ha podido crear la carpeta de worktrees."))
        }
        Err(Blocked::Failed(why)) => bail!(why),
    }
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
