// implements: rollback
//! `alondra rollback`: return the client and the service to the previous installed release from the
//! signed archives the local release keeps, with nothing but this Mac: no daemon, task or network.
mod system;
#[cfg(test)]
mod tests;

use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use alondra_core::update::parse;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::doctor::Status;
use crate::update::{self, Waited};

const MANIFEST: &str = "manifest.json";
const TARGET: &str = "aarch64-apple-darwin";
const RACK: &str = "alondra";
const BINARIES: [&str; 4] = ["alondra", "alondrad", "alondrad-launcher", "alondra-spec"];
const HOSTS: [&str; 3] = ["sdk/alondra-host", "codex/alondra-codex-host", "antigravity/alondra-antigravity-host"];
const ASSETS: [&str; 6] = [".claude-plugin", "plugin", "plugin-orchestrator", "sdk", "codex", "antigravity"];
const LICENSES: [&str; 2] = ["LICENSE.md", "THIRD_PARTY_NOTICES.md"];

/// What rollback asks of the system; the real one runs the macOS tools, the tests answer from memory.
pub(crate) trait System {
    fn archive_entries(&self, archive: &Path) -> Result<Vec<String>>;
    fn extract(&self, archive: &Path, into: &Path) -> Result<()>;
    fn verify_signature(&self, binary: &Path) -> Result<()>;
    fn reported_version(&self, binary: &Path) -> Result<String>;
    fn preflight(&self, daemon: &Path) -> Result<(), String>;
    fn repair_service(&self, cli: &Path) -> Result<(), Vec<String>>;
    fn restart_service(&self) -> Result<(), String>;
    fn service_info(&self) -> Option<Value>;
    fn now(&self) -> Instant;
    fn sleep(&self, time: Duration);
}

pub(crate) struct Layout {
    pub prefix: PathBuf,
    pub cache: PathBuf,
}

pub(crate) enum Request {
    Previous,
    To(String),
    Release,
}

pub fn run(to: Option<String>, release: bool) -> Result<()> {
    let exe = std::env::current_exe()?;
    let Some(prefix) = alondra_host::brew::brew_prefix(&exe) else {
        let path = exe.display();
        bail!(trf!("{path} is not a Homebrew install: there is no earlier version to go back to", "{path} no está instalado con Homebrew: no hay una versión anterior a la que volver"));
    };
    let home = std::env::var_os("HOME").map(PathBuf::from).context("HOME is not set")?;
    let layout = Layout { prefix: prefix.clone(), cache: home.join("Library/Caches/Alondra/releases") };
    let request = match (to, release) {
        (_, true) => Request::Release,
        (Some(version), _) => Request::To(version),
        _ => Request::Previous,
    };
    rollback(&layout, &system::Real { prefix }, &request, &mut std::io::stdout())
}

pub(crate) fn rollback(layout: &Layout, system: &dyn System, request: &Request, out: &mut dyn Write) -> Result<()> {
    if matches!(request, Request::Release) {
        return release(layout, out);
    }
    let installed = installed_version(&layout.prefix)?;
    let version = choose(&layout.cache, &installed, request)?;
    let archive = verified_archive(&layout.cache, &version, system)?;
    let keg = keg_of(&layout.prefix, &version);
    if keg.is_dir() {
        verify_keg(&keg, &version, system)?;
    } else {
        stage(&layout.prefix, &archive, &version, system)?;
    }
    system.preflight(&keg.join("bin/alondrad")).map_err(|reason| anyhow::anyhow!(trf!(
        "alondrad {version} refuses to start on this HOME: {reason}", "alondrad {version} no arranca con este HOME: {reason}")))?;
    let before = snapshot(&layout.prefix);
    point_at(&layout.prefix, &keg, &version)?;
    let outcome = bring_up(&layout.prefix, &version, system);
    match outcome {
        Ok(()) => {
            line(out, Status::Pass, &trf!("Installed alondra {version}", "Instalada alondra {version}"));
            line(out, Status::Pass, &trf!("alondra {version} runs as client and service", "alondra {version} se ejecuta como cliente y servicio"));
            line(out, Status::Pass, &trf!("Updates are held: run `alondra rollback --release` to resume them", "Las actualizaciones están detenidas: ejecuta `alondra rollback --release` para reanudarlas"));
            Ok(())
        }
        Err(error) => {
            restore(&before);
            let repaired = system.repair_service(&layout.prefix.join("opt/alondra/bin/alondra"));
            let back = installed_version(&layout.prefix).unwrap_or_default();
            let note = if repaired.is_ok() { trf!("alondra {back} is installed again", "alondra {back} vuelve a estar instalada") } else { trf!("run `alondra doctor --fix` to repair the service", "ejecuta `alondra doctor --fix` para reparar el servicio") };
            Err(error.context(note))
        }
    }
}

fn line(out: &mut dyn Write, status: Status, text: &str) {
    let _ = writeln!(out, "{}", update::step(status, text));
}

fn bring_up(prefix: &Path, version: &str, system: &dyn System) -> Result<()> {
    let cli = prefix.join("opt/alondra/bin/alondra");
    system.repair_service(&cli).map_err(|lines| anyhow::anyhow!(lines.join("\n")))
        .context(tr!("The service could not be brought up to date", "No se pudo poner al día el servicio"))?;
    let outcome = update::wait_for_daemon(version, || system.service_info(), || system.now(), |time| system.sleep(time), update::WAIT, || system.restart_service());
    if outcome != Waited::Running {
        let reason = update::describe(&outcome, version);
        bail!(trf!("The service did not reach {version}: {reason}", "El servicio no llegó a {version}: {reason}"));
    }
    let client = system.reported_version(&cli)?;
    if client != version {
        bail!(trf!("The client reports {client}, not {version}", "El cliente dice {client}, no {version}"));
    }
    Ok(())
}

fn rack(prefix: &Path) -> PathBuf {
    prefix.join("Cellar").join(RACK)
}

fn keg_of(prefix: &Path, version: &str) -> PathBuf {
    rack(prefix).join(version)
}

fn pin_of(prefix: &Path) -> PathBuf {
    prefix.join("var/homebrew/pinned").join(RACK)
}

fn installed_version(prefix: &Path) -> Result<String> {
    let target = std::fs::read_link(prefix.join("opt").join(RACK)).context(tr!("Alondra is not linked in Homebrew's opt folder", "Alondra no está enlazada en la carpeta opt de Homebrew"))?;
    target.file_name().and_then(|name| name.to_str()).map(str::to_owned).context("the opt link of alondra names no version")
}

fn cached_versions(cache: &Path) -> Vec<(u64, u64, u64)> {
    let Ok(entries) = std::fs::read_dir(cache) else { return Vec::new() };
    let mut found: Vec<_> = entries.flatten()
        .filter(|entry| entry.path().join(MANIFEST).is_file())
        .filter_map(|entry| parse(entry.file_name().to_str()?))
        .collect();
    found.sort_unstable();
    found
}

fn choose(cache: &Path, installed: &str, request: &Request) -> Result<String> {
    let cached = cached_versions(cache);
    let shown = |(a, b, c): (u64, u64, u64)| format!("{a}.{b}.{c}");
    match request {
        Request::To(version) => {
            let wanted = parse(version).with_context(|| trf!("{version} is not a version", "{version} no es una versión"))?;
            if !cached.contains(&wanted) {
                bail!(trf!("Version {version} is not cached", "La versión {version} no está guardada"));
            }
            if shown(wanted) == installed {
                bail!(trf!("alondra {installed} is already installed", "alondra {installed} ya está instalada"));
            }
            Ok(shown(wanted))
        }
        _ => {
            let current = parse(installed).with_context(|| trf!("{installed} is not a version", "{installed} no es una versión"))?;
            cached.into_iter().rfind(|version| *version < current).map(shown)
                .with_context(|| trf!("No older version is cached", "No hay ninguna versión anterior guardada"))
        }
    }
}

fn verified_archive(cache: &Path, version: &str, system: &dyn System) -> Result<PathBuf> {
    let folder = cache.join(version);
    let manifest: Value = serde_json::from_slice(&std::fs::read(folder.join(MANIFEST)).context(MANIFEST)?).context(MANIFEST)?;
    let name = format!("alondra-{version}-{TARGET}.tar.gz");
    let expected = manifest["archives"][&name].as_str().filter(|_| manifest["version"] == version)
        .with_context(|| trf!("The manifest of {version} does not list {name}", "El manifiesto de {version} no incluye {name}"))?;
    let archive = folder.join(&name);
    let found = sha256_hex(&std::fs::read(&archive).with_context(|| archive.display().to_string())?);
    if found != expected {
        bail!(trf!("The cached archive of {version} does not match its manifest: checksum mismatch", "El archivo guardado de {version} no coincide con su manifiesto: la suma no cuadra"));
    }
    for entry in system.archive_entries(&archive)? {
        let plain = Path::new(&entry).components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        if !plain {
            bail!(trf!("The archive of {version} holds an unsafe path: {entry}", "El archivo de {version} contiene una ruta insegura: {entry}"));
        }
    }
    Ok(archive)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn stage(prefix: &Path, archive: &Path, version: &str, system: &dyn System) -> Result<()> {
    let staging = rack(prefix).join(format!(".rollback-{version}"));
    let result = unpack_and_verify(&staging, archive, version, system)
        .and_then(|keg| std::fs::rename(keg, keg_of(prefix, version)).map_err(Into::into));
    let _ = std::fs::remove_dir_all(&staging);
    result
}

fn unpack_and_verify(staging: &Path, archive: &Path, version: &str, system: &dyn System) -> Result<PathBuf> {
    let _ = std::fs::remove_dir_all(staging);
    let unpacked = staging.join("unpacked");
    std::fs::create_dir_all(&unpacked)?;
    system.extract(archive, &unpacked)?;
    let keg = staging.join("keg");
    let assets = keg.join("libexec").join(RACK);
    std::fs::create_dir_all(keg.join("bin"))?;
    std::fs::create_dir_all(&assets)?;
    for name in BINARIES {
        move_if_present(&unpacked.join(name), &keg.join("bin").join(name))?;
    }
    for name in ASSETS {
        move_if_present(&unpacked.join(name), &assets.join(name))?;
    }
    for name in LICENSES {
        move_if_present(&unpacked.join(name), &keg.join(name))?;
    }
    verify_keg(&keg, version, system)?;
    Ok(keg)
}

fn move_if_present(from: &Path, to: &Path) -> Result<()> {
    if from.symlink_metadata().is_ok() {
        std::fs::rename(from, to).with_context(|| to.display().to_string())?;
    }
    Ok(())
}

fn verify_keg(keg: &Path, version: &str, system: &dyn System) -> Result<()> {
    let assets = keg.join("libexec").join(RACK);
    let signed = BINARIES.iter().map(|name| keg.join("bin").join(name)).chain(HOSTS.iter().map(|host| assets.join(host)));
    for binary in signed.filter(|binary| binary.exists()) {
        let shown = binary.display();
        system.verify_signature(&binary).with_context(|| trf!("{shown} is not signed by the release team", "{shown} no está firmado por el equipo de la versión"))?;
    }
    for name in ["alondra", "alondrad"] {
        let binary = keg.join("bin").join(name);
        if !binary.exists() {
            bail!(trf!("The archive of {version} holds no {name}", "El archivo de {version} no incluye {name}"));
        }
        let reported = system.reported_version(&binary)?;
        if reported != version {
            bail!(trf!("{name} reports {reported}, not {version}", "{name} dice {reported}, no {version}"));
        }
    }
    Ok(())
}

type Links = Vec<(PathBuf, Option<PathBuf>)>;

fn link_paths(prefix: &Path) -> Vec<PathBuf> {
    let bins = BINARIES.iter().map(|name| prefix.join("bin").join(name));
    [prefix.join("opt").join(RACK), pin_of(prefix)].into_iter().chain(bins).collect()
}

fn snapshot(prefix: &Path) -> Links {
    link_paths(prefix).into_iter().map(|path| { let target = std::fs::read_link(&path).ok(); (path, target) }).collect()
}

fn restore(links: &Links) {
    for (path, target) in links {
        let _ = match target {
            Some(target) => replace_link(path, target),
            None => std::fs::remove_file(path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        };
    }
}

fn replace_link(link: &Path, target: &Path) -> std::io::Result<()> {
    let name = link.file_name().and_then(|n| n.to_str()).unwrap_or("link");
    let temporary = link.with_file_name(format!(".{name}.rollback"));
    let _ = std::fs::remove_file(&temporary);
    if let Some(folder) = link.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::os::unix::fs::symlink(target, &temporary)?;
    std::fs::rename(&temporary, link)
}

fn point_at(prefix: &Path, keg: &Path, version: &str) -> Result<()> {
    let versioned = Path::new("../Cellar").join(RACK).join(version);
    replace_link(&prefix.join("opt").join(RACK), &versioned)?;
    for name in BINARIES {
        let link = prefix.join("bin").join(name);
        if keg.join("bin").join(name).exists() {
            replace_link(&link, &versioned.join("bin").join(name))?;
        } else if link.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink()) {
            std::fs::remove_file(&link)?;
        }
    }
    replace_link(&pin_of(prefix), &Path::new("../../../Cellar").join(RACK).join(version))?;
    Ok(())
}

fn release(layout: &Layout, out: &mut dyn Write) -> Result<()> {
    let pin = pin_of(&layout.prefix);
    if pin.symlink_metadata().is_ok() {
        std::fs::remove_file(&pin)?;
        let _ = std::fs::remove_dir(pin.parent().unwrap_or(&layout.prefix));
    }
    line(out, Status::Pass, tr!("Updates resume: run `alondra update` to install the newest release", "Las actualizaciones se reanudan: ejecuta `alondra update` para instalar la última versión"));
    Ok(())
}
