// implements: spec-cli
//! `alondra spec`: what the specs of a repository need validated, and the commands that run a
//! component's suites and record a verdict. It reads the files git lists and never talks to the
//! service (`docs/architecture/specs.md`).
#[macro_use]
mod i18n;
mod back;
pub mod changed_files;
mod digests;
mod help;
mod history;
mod lint;
mod migrate;
mod probata_project;
mod validate_answer;
mod replay;

#[cfg(test)]
#[path = "../../test_support.rs"]
mod test_support;

pub use i18n::{Lang, set_for_this_thread};
pub use help::translated;

use std::io::{Read, Write};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

use alondra_spec_engine::{Code, Engine, Entry, Evidence, Files, Kind, LintLimits, Problem, Project, Report, ReportStatus, Run, State, Verdict, join_entries, load, read_results, read_settings};
use anyhow::{Context, Result, bail};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};

const CLEAN: i32 = 0;
const PENDING: i32 = 1;
const UNREADABLE: i32 = 2;
const NOT_JOINED: i32 = 1;
const CITES_LINES: i32 = 1;
const SETTINGS_PATH: &str = "alondra.toml";

const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;
const LEFTOVER_OUTPUT_WAIT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);

#[derive(Subcommand)]
pub enum SpecCmd {
    #[command(about = tr!("List what is not validated; it runs nothing and writes nothing", "Lista lo que falta por validar; no ejecuta ni escribe nada"),
        long_about = tr!("List every validation that is missing or stale and, in a project Probata reads, every changed file no spec covers. It never runs a command, starts an agent or writes a file. It exits with 0 when nothing is missing, 1 when something is and 2 when the specs cannot be read.", "Lista cada validación que falta o caducó y, en un proyecto que lee Probata, cada archivo cambiado que ninguna spec cubre. Nunca ejecuta un comando, lanza un agente ni escribe un archivo. Sale con 0 si no falta nada, con 1 si falta algo y con 2 si las specs no se pueden leer."))]
    Validate {
        #[arg(long, value_name = "FILE", help = tr!("Test results as JUnit XML: each declared test must appear in them as passed", "Resultados de test en JUnit XML: cada test declarado debe aparecer en ellos como aprobado"))]
        junit: Option<PathBuf>,
        #[arg(long, help = tr!("Name, for each stale validation, the inputs whose change made it stale", "Nombra, para cada validación caducada, las entradas cuyo cambio la caducó"))]
        why: bool,
        #[arg(long, value_name = "COMMIT", help = tr!("In a project Probata reads, list the files changed since they left this commit that no spec covers; without it, since they left the default branch of origin", "En un proyecto que lee Probata, lista los archivos cambiados desde que se separaron de este commit que ninguna spec cubre; sin ella, desde que se separaron de la rama por defecto de origin"))]
        base: Option<String>,
    },
    #[command(about = tr!("Count the validations each commit of a range re-opens, direct or collateral", "Cuenta las validaciones que reabre cada commit de un rango, directas o colaterales"),
        long_about = tr!("For each commit of <from>..<to> on the line of first parents, read from git without checking it out, list the validations whose fingerprint differs from its parent's. A re-open is direct when the commit changed what the validation is about (a suite's command or test files, a scenario's text, background and pictures or a test function that declares it, a judgment's evidence, a section's text or what it explains) and collateral otherwise. With --merge, the validations of the merge of two revisions against each side. It never writes a file.", "Para cada commit de <from>..<to> en la línea de primeros padres, leído de git sin sacarlo, lista las validaciones cuya huella difiere de la de su padre. Una reapertura es directa si el commit cambió aquello de lo que trata la validación (el comando o los archivos de test de una suite, el texto, el fondo y las imágenes de un escenario o una función de test que lo declara, la evidencia de un juicio, el texto de una sección o lo que explica) y colateral si no. Con --merge, las validaciones de la mezcla de dos revisiones frente a cada lado. Nunca escribe un archivo."))]
    Replay {
        #[arg(value_name = "FROM..TO", required_unless_present = "merge", conflicts_with = "merge", help = tr!("The range of commits, as git writes it", "El rango de commits, como lo escribe git"))]
        range: Option<String>,
        #[arg(long, num_args = 2, value_names = ["OURS", "THEIRS"], help = tr!("Replay the merge of two revisions instead", "Reproduce en su lugar la mezcla de dos revisiones"))]
        merge: Option<Vec<String>>,
    },
    #[command(about = tr!("Report where specs make validations collide; it runs nothing and writes nothing", "Informa de dónde las specs hacen chocar validaciones; no ejecuta ni escribe nada"),
        long_about = tr!("Read the specs offline and warn where a validation rests on more than it is about, so unrelated changes re-open it: suites of a component that owns more files than the limit, files two components own, judgments with no evidence pattern, long documents a component rests on whole, dependencies on a whole component, files many components name as an input, and suites that run exactly the same command. Each warning is `path:line: rule: subject: message`. It exits with 0 whatever it finds and 2 when the specs cannot be read.", "Lee las specs sin conexión y avisa donde una validación se apoya en más de aquello de lo que trata, de modo que cambios ajenos la reabren: suites de un componente que posee más archivos que el límite, archivos que poseen dos componentes, juicios sin patrón de evidencia, documentos largos en los que un componente se apoya enteros, dependencias de un componente entero, archivos que muchos componentes nombran como entrada y suites que ejecutan exactamente el mismo comando. Cada aviso es `ruta:línea: regla: sujeto: mensaje`. Sale con 0 encuentre lo que encuentre y con 2 si las specs no se pueden leer."))]
    Lint {
        #[arg(long, value_name = "N", default_value_t = LintLimits::default().owned_files, help = tr!("The files a component may own before its suites are catch-alls", "Los archivos que puede poseer un componente antes de que sus suites lo abarquen todo"))]
        max_owned_files: usize,
        #[arg(long, value_name = "N", default_value_t = LintLimits::default().document_lines, help = tr!("The lines a document may have before resting on it whole is reported", "Las líneas que puede tener un documento antes de avisar de que se apoyan en él entero"))]
        max_document_lines: usize,
        #[arg(long, value_name = "N", default_value_t = LintLimits::default().shared_inputs, help = tr!("The components that may name one file as an input before it is a global input", "Los componentes que pueden nombrar un archivo como entrada antes de que sea una entrada global"))]
        max_shared_inputs: usize,
    },
    #[command(about = tr!("Run the suites of a component, or every suite not validated, and record the ones that end well", "Ejecuta las suites de un componente, o todas las que faltan por validar, y registra las que terminan bien"),
        long_about = tr!("Run the suites of a component and record the ones that end well; a suite already validated at its current fingerprint is not run again unless --force asks for it. Without a component, run every suite whose ledger entry is missing or stale, one command after another: suites whose commands are exactly the same share one run, with the longest time limit of them, and each takes its verdict. The commands of the component that owns the rest of the repository run after the others. It prints one line per suite and, once per command, the output of the ones that failed. It exits with 0 when every suite it ran is recorded, 1 when one failed and 2 when one cannot be run.", "Ejecuta las suites de un componente y registra las que terminan bien; una suite ya validada con su huella actual no se ejecuta otra vez salvo que --force lo pida. Sin componente, ejecuta cada suite cuya entrada del ledger falta o caducó, un comando tras otro: las suites con exactamente el mismo comando comparten una ejecución, con el mayor de sus tiempos límite, y cada una toma su veredicto. Los comandos del componente que se queda el resto del repositorio se ejecutan después de los demás. Imprime una línea por suite y, una vez por comando, la salida de las que fallaron. Sale con 0 si registró cada suite que ejecutó, con 1 si alguna falló y con 2 si alguna no se puede ejecutar."))]
    Run {
        #[arg(help = tr!("The id of the component; without it, every suite not validated", "El identificador del componente; sin él, cada suite que falta por validar"))]
        component: Option<String>,
        #[arg(long, value_name = "ID", requires = "component", help = tr!("Run only this suite", "Ejecuta solo esta suite"))]
        suite: Option<String>,
        #[arg(long, help = tr!("Commit the ledger entries it wrote, and only them, and push them when the branch has an upstream of its own name", "Hace commit de las entradas del ledger que escribió, y solo de ellas, y las sube si la rama tiene un upstream con su mismo nombre"))]
        commit: bool,
        #[arg(long, help = tr!("Run and record the suites already validated again", "Ejecuta y registra de nuevo las suites que ya están validadas"))]
        force: bool,
    },
    #[command(about = tr!("Record the verdict of a judgment", "Registra el veredicto de un juicio"))]
    Record {
        #[arg(help = tr!("<spec>/<scenario>, or the id of a reference section", "<spec>/<escenario>, o el identificador de una sección de referencia"))]
        subject: String,
        #[arg(long, value_enum, help = tr!("What was judged", "Qué se juzgó"))]
        kind: RecordKind,
        #[arg(long, value_enum, help = tr!("The verdict", "El veredicto"))]
        verdict: RecordVerdict,
        #[arg(long, value_name = "FILE", help = tr!("An evidence file: a capture or a video", "Un archivo de evidencia: una captura o un vídeo"))]
        evidence: Vec<PathBuf>,
        #[arg(long, help = tr!("On a Probata project, why the tests check what the rule says", "En un proyecto Probata, por qué los tests comprueban lo que dice la regla"))]
        reasoning: Option<String>,
        #[arg(long, value_name = "TEXT", help = tr!("On a Probata project, the nearest wrong behaviour the tests would catch", "En un proyecto Probata, el comportamiento erróneo más cercano que los tests detectarían"))]
        nearest_wrong: Option<String>,
        #[arg(long, value_name = "METHOD", help = tr!("On a Probata project, the judgment method judged with --kind judged", "En un proyecto Probata, el método de juicio que se juzga con --kind judged"))]
        method: Option<String>,
        #[arg(long, value_enum, help = tr!("On a Probata project, who judged the method", "En un proyecto Probata, quién juzgó el método"))]
        by: Option<RecordJudge>,
        #[arg(long, value_name = "NAME", help = tr!("On a Probata project, the model that judged; it is kept with the verdict and never reopens the judgment", "En un proyecto Probata, el modelo que juzgó; se guarda con el veredicto y nunca reabre el juicio"))]
        model: Option<String>,
    },
    #[command(about = tr!("Rewrite these specs as a project Probata reads, in the working tree", "Reescribe estas specs como un proyecto que lee Probata, en el árbol de trabajo"),
        long_about = tr!("Rewrite the specs of Alondra's own engine as a project Probata reads: method tags on every scenario, the TOML of each component, decisions as ADRs, the marks of the tests and an `implements:` line in each file one component claims. It starts only from specs with nothing left to validate, writes the working tree and commits nothing. It exits with 0 when it wrote the migration, 1 when something is left to validate or a doc string cannot be kept exactly, and 2 when the specs cannot be read.", "Reescribe las specs del motor propio de Alondra como un proyecto que lee Probata: etiquetas de método en cada escenario, el TOML de cada componente, las decisiones como ADR, las marcas de los tests y una línea `implements:` en cada fichero que reclama un componente. Solo parte de specs sin nada por validar, escribe en el árbol de trabajo y no hace commit. Sale con 0 si escribió la migración, con 1 si queda algo por validar o un bloque de texto no se puede conservar tal cual, y con 2 si las specs no se pueden leer."))]
    Migrate {
        #[arg(long, value_name = "FILE", help = tr!("Write where each rule, mark, decision and file went, as JSON", "Escribe adónde fue cada regla, marca, decisión y fichero, en JSON"))]
        report: Option<PathBuf>,
        #[arg(long, conflicts_with = "back", help = tr!("Compute and check the migration without writing anything, even with validations left", "Calcula y comprueba la migración sin escribir nada, aunque queden validaciones"))]
        dry_run: bool,
        #[arg(long, conflicts_with_all = ["back", "dry_run"], help = tr!("Convert a branch made before the migration, even with validations left: they stay pending, and only valid judgments carry", "Convierte una rama anterior a la migración aunque queden validaciones: siguen pendientes y solo se trasladan los juicios vigentes"))]
        branch: bool,
        #[arg(long, value_name = "COMMIT", help = tr!("Go back to Alondra's engine from the commit that migrated: what nobody changed since gets its bytes back, the rest is converted and listed", "Vuelve al motor de Alondra desde el commit que migró: lo que nadie cambió después recupera sus bytes, el resto se convierte y se lista"))]
        back: Option<String>,
    },
    #[command(about = tr!("Print the specs, boundaries, decisions and reference sections as JSON", "Imprime las specs, fronteras, decisiones y secciones de referencia en JSON"))]
    List,
    #[command(about = tr!("Print what a fresh implementer of a component receives", "Imprime lo que recibe quien implementa un componente desde cero"))]
    Packet {
        #[arg(help = tr!("The id of the component", "El identificador del componente"))]
        component: String,
    },
    #[command(about = tr!("Join two versions of a ledger entry: git's merge driver for the ledger", "Une dos versiones de una entrada del ledger: el merge driver de git para el ledger"),
        long_about = tr!("Join two versions of a ledger entry into one that keeps the fingerprints of both, and write it over our version. git runs it as the merge driver of the ledger, with %O %A %B %P. It exits with 0 when it joined them and 1 when a version cannot be read, leaving ours as it was.", "Une dos versiones de una entrada del ledger en una que guarda las huellas de ambas, y la escribe sobre nuestra versión. git lo ejecuta como merge driver del ledger, con %O %A %B %P. Sale con 0 si las unió y con 1 si una versión no se puede leer, y deja la nuestra como estaba."))]
    MergeLedger {
        #[arg(help = tr!("The version both started from; it is not read", "La versión de la que partieron ambas; no se lee"))]
        common: PathBuf,
        #[arg(help = tr!("Our version, which gets the joined entry", "Nuestra versión, que recibe la entrada unida"))]
        ours: PathBuf,
        #[arg(help = tr!("Their version", "Su versión"))]
        theirs: PathBuf,
        #[arg(help = tr!("The path of the entry in the repository", "La ruta de la entrada en el repositorio"))]
        path: String,
    },
    #[command(about = tr!("Register a program as the merge driver of the ledger in this clone", "Registra un programa como merge driver del ledger en este clon"),
        long_about = tr!("Write the git configuration that makes git run `<program> spec merge-ledger` on the ledger. Refused, leaving the configuration as it was, when the program does not exist or does not answer `spec merge-ledger`.", "Escribe la configuración de git que hace que git ejecute `<program> spec merge-ledger` sobre el ledger. Se rechaza, sin tocar la configuración, si el programa no existe o no responde a `spec merge-ledger`."))]
    RegisterMergeDriver {
        #[arg(help = tr!("The alondra program git will run", "El programa alondra que ejecutará git"))]
        program: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum RecordKind {
    Adequate,
    Composition,
    Judged,
    Reference,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum RecordJudge {
    Agent,
    Person,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum RecordVerdict {
    Met,
    Unmet,
}

#[derive(Parser)]
#[command(name = "alondra-spec", about = tr!("What the specs of this repository need validated", "Qué falta por validar en las specs de este repositorio"))]
struct Standalone {
    #[arg(long, global = true, help = tr!("Machine-readable output", "Salida para máquinas"))]
    json: bool,
    #[command(subcommand)]
    command: SpecCmd,
}

/// The `alondra-spec` binary: the same commands without the rest of the terminal.
pub fn standalone() -> Result<()> {
    let cli = Standalone::from_arg_matches(&standalone_command().get_matches())?;
    run(cli.command, cli.json)
}

/// What `alondra-spec <args>` prints and ends with in the checkout `root`, whose files are `paths`.
pub fn standalone_in(args: impl IntoIterator<Item = std::ffi::OsString>, root: &Path, paths: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    let cli = Standalone::from_arg_matches(&standalone_command().try_get_matches_from(args)?)?;
    run_in(root, paths, cli.command, cli.json, out)
}

fn standalone_command() -> clap::Command {
    translated(Standalone::command())
}

/// A judgment whose ledger entry is written without `alondra spec record`.
pub struct LedgerJudgment {
    /// What `alondra spec validate` names; on a Probata project, `component/rule [method]`.
    pub subject: String,
    pub kind: RecordKind,
    pub verdict: RecordVerdict,
    pub evidence: Vec<PathBuf>,
    pub reasoning: Option<String>,
    pub nearest_wrong: Option<String>,
}

/// Writes the ledger entry of one judgment into the checkout that holds `folder`, as an agent's
/// `alondra spec record` does; evidence paths are relative to the checkout's root. False when no
/// entry was written, with why in `out`.
pub fn record_at(folder: &Path, judgment: &LedgerJudgment, out: &mut dyn Write) -> Result<bool> {
    let root = repository_root(folder)?;
    if let Ok(Ok(settings)) = settings_at(&root)
        && settings.specs.engine == Engine::Probata
    {
        return probata_project::record_agent(&root, &settings, judgment, out);
    }
    let paths = listed(&root)?;
    let LedgerJudgment { subject, kind, verdict, evidence, .. } = judgment;
    let evidence = evidence.iter().map(|path| root.join(path)).collect();
    let command = SpecCmd::Record { subject: subject.clone(), kind: *kind, verdict: *verdict, evidence, reasoning: None, nearest_wrong: None, method: None, by: None, model: None };
    Ok(run_in(&root, paths, command, false, out)? == CLEAN)
}

/// The answer of `spec_validate`: what `alondra spec validate --json` says is not validated in the
/// checkout that holds `folder`, narrowed to `component`, with the findings of `alondra spec lint`
/// under `lint` for a project of Alondra's own engine. Runs and writes nothing.
pub fn validate_at(folder: &Path, component: Option<&str>) -> Result<serde_json::Value> {
    let root = repository_root(folder)?;
    let json_of = |command: SpecCmd| -> Result<serde_json::Value> {
        let mut out = Vec::new();
        run_in(&root, listed(&root)?, command, true, &mut out)?;
        serde_json::from_slice(&out).with_context(|| String::from_utf8_lossy(&out).into_owned())
    };
    let mut report = json_of(SpecCmd::Validate { junit: None, why: false, base: None })?;
    let own_engine = matches!(settings_at(&root), Ok(Ok(settings)) if settings.specs.engine != Engine::Probata);
    if own_engine && report["status"] != "unreadable" {
        let limits = LintLimits::default();
        let lint = SpecCmd::Lint { max_owned_files: limits.owned_files, max_document_lines: limits.document_lines, max_shared_inputs: limits.shared_inputs };
        report["lint"] = json_of(lint)?["findings"].take();
    }
    Ok(validate_answer::short(report, component))
}

pub fn run(command: SpecCmd, json: bool) -> Result<()> {
    let code = match command {
        SpecCmd::MergeLedger { ours, theirs, path, .. } => merge_ledger(&std::env::current_dir()?, &ours, &theirs, &path, &mut std::io::stdout())?,
        SpecCmd::RegisterMergeDriver { program } => register_merge_driver(&std::env::current_dir()?, &program, &mut std::io::stdout())?,
        command => {
            let root = repository_root(&std::env::current_dir()?)?;
            let paths = listed(&root)?;
            run_in(&root, paths, command, json, &mut std::io::stdout())?
        }
    };
    match code {
        CLEAN => Ok(()),
        code => std::process::exit(code),
    }
}

/// The files of a checkout that git lists, read from the working tree. A path that leaves the
/// checkout through a link is not read.
struct Checkout {
    root: PathBuf,
    paths: Vec<String>,
    remembered: digests::Remembered,
}

impl Files for Checkout {
    fn paths(&self) -> Vec<String> {
        self.paths.clone()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let real = self.root.join(path).canonicalize().ok()?;
        if !real.starts_with(&self.root) {
            return None;
        }
        std::fs::read(real).ok()
    }

    fn digest(&self, path: &str) -> Option<String> {
        self.remembered.digest(&self.root, path, || self.read(path))
    }
}

fn repository_root(from: &Path) -> Result<PathBuf> {
    let output = Command::new("git").arg("-C").arg(from).args(["rev-parse", "--show-toplevel"]).stderr(Stdio::null()).output().context(tr!("git is not installed", "git no está instalado"))?;
    if !output.status.success() {
        bail!(tr!("This folder is not inside a git repository", "Esta carpeta no está dentro de un repositorio git"));
    }
    Ok(PathBuf::from(String::from_utf8(output.stdout)?.trim_end()).canonicalize()?)
}

fn listed(root: &Path) -> Result<Vec<String>> {
    let output = Command::new("git").arg("-C").arg(root).args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"]).stderr(Stdio::null()).output()?;
    if !output.status.success() {
        bail!(tr!("git could not list the files of this repository", "git no pudo listar los archivos de este repositorio"));
    }
    let mut paths: Vec<String> = String::from_utf8(output.stdout)?.split('\0').filter(|path| !path.is_empty() && root.join(path).is_file()).map(str::to_owned).collect();
    paths.sort();
    paths.dedup();
    Ok(paths)
}

pub fn run_in(root: &Path, paths: Vec<String>, command: SpecCmd, json: bool, out: &mut dyn Write) -> Result<i32> {
    run_with(root, paths, command, json, out, &history::Git::new(root))
}

fn run_with(root: &Path, paths: Vec<String>, command: SpecCmd, json: bool, out: &mut dyn Write, history: &dyn history::History) -> Result<i32> {
    if let SpecCmd::MergeLedger { ours, theirs, path, .. } = &command {
        return merge_ledger(root, ours, theirs, path, out);
    }
    if let SpecCmd::RegisterMergeDriver { program } = &command {
        return register_merge_driver(root, program, out);
    }
    if let SpecCmd::Migrate { back: Some(commit), report, .. } = &command {
        return migrate_back(root, paths, commit, report.as_deref(), json, out, history);
    }
    if let Ok(Ok(settings)) = settings_at(root)
        && settings.specs.engine == Engine::Probata
    {
        return probata_project::run(&root.canonicalize()?, &settings, command, json, out);
    }
    if let SpecCmd::Replay { range, merge } = &command {
        return match (range, merge.as_deref()) {
            (_, Some([ours, theirs])) => replay::replay_merge(history, ours, theirs, json, out),
            (Some(range), _) => replay::replay(history, range, json, out),
            _ => Ok(UNREADABLE),
        };
    }
    let root = root.canonicalize()?;
    let checkout = Checkout { remembered: digests::Remembered::open(&root), root, paths };
    if let SpecCmd::Validate { base: Some(_), .. } = &command {
        let report = Report::unreadable(vec![Problem { path: SETTINGS_PATH.to_owned(), line: 0, code: Code::InvalidSettings, message: "`validate --base` needs `engine = 'probata'` in [specs]".to_owned() }]);
        match json {
            true => writeln!(out, "{}", report.to_json())?,
            false => write!(out, "{}", rendered(&report, &[]))?,
        }
        return Ok(UNREADABLE);
    }
    if let SpecCmd::Validate { junit, why, .. } = &command {
        let (report, explained) = validated(&checkout, junit.as_deref(), why.then_some(history));
        match json {
            true if *why => {
                let report = report.to_json();
                let body = report.trim_end().strip_suffix('}').unwrap_or(&report).trim_end();
                writeln!(out, "{body},\n  \"why\": {}\n}}", replay::why_json(&explained))?
            }
            true => writeln!(out, "{}", report.to_json())?,
            false => write!(out, "{}", rendered(&report, &explained))?,
        }
        return Ok(exit_code(report.status));
    }
    let project = match load(&checkout) {
        Ok(project) => project,
        Err(problems) => {
            write!(out, "{}", rendered(&Report::unreadable(problems), &[]))?;
            return Ok(UNREADABLE);
        }
    };
    match command {
        SpecCmd::Validate { .. } | SpecCmd::Replay { .. } | SpecCmd::MergeLedger { .. } | SpecCmd::RegisterMergeDriver { .. } => Ok(CLEAN),
        SpecCmd::Run { component, suite, commit, force } => {
            let mut written = vec![];
            let code = match component {
                Some(component) => run_suites(&checkout.root, &project, &component, suite.as_deref(), force, &mut written, out)?,
                None => run_pending(&checkout.root, &project, &mut written, out)?,
            };
            match commit && !written.is_empty() {
                true => match commit_ledger(&checkout.root, &written, out)? {
                    CLEAN => Ok(code),
                    failed => Ok(failed),
                },
                false => Ok(code),
            }
        }
        SpecCmd::Record { subject, kind, verdict, evidence, .. } => record(&checkout.root, &project, &subject, kind, verdict, &evidence, out),
        SpecCmd::Lint { max_owned_files, max_document_lines, max_shared_inputs } => {
            let limits = LintLimits { owned_files: max_owned_files, document_lines: max_document_lines, shared_inputs: max_shared_inputs };
            let cites_lines = lint::lint(&project, &checkout, &limits, json, out)?;
            Ok(if cites_lines { CITES_LINES } else { CLEAN })
        }
        SpecCmd::List => {
            writeln!(out, "{}", project.listing())?;
            Ok(CLEAN)
        }
        SpecCmd::Packet { component } => answered(project.packet(&component), out, |packet, out| Ok(write!(out, "{packet}")?)),
        SpecCmd::Migrate { report, dry_run, branch, .. } => migrate_here(&checkout, &project, report.as_deref(), dry_run, branch, json, out),
    }
}

fn validated(checkout: &Checkout, junit: Option<&Path>, why: Option<&dyn history::History>) -> (Report, Vec<replay::Why>) {
    let project = match load(checkout) {
        Ok(project) => project,
        Err(problems) => return (Report::unreadable(problems), Vec::new()),
    };
    let report = match junit {
        None => project.report(None),
        Some(junit) => {
            let path = junit.display().to_string();
            let unread = |problem: Problem| Report::unreadable(vec![Problem { path: path.clone(), ..problem }]);
            match std::fs::read(junit) {
                Ok(bytes) => match read_results(&bytes) {
                    Ok(results) => project.report(Some(&results)),
                    Err(problem) => unread(problem),
                },
                Err(error) => unread(Problem { code: Code::InvalidResults, path: String::new(), line: 0, message: error.to_string() }),
            }
        }
    };
    let explained = why.map(|history| replay::explain(history, &project, &report)).unwrap_or_default();
    (report, explained)
}

fn exit_code(status: ReportStatus) -> i32 {
    match status {
        ReportStatus::Clean => CLEAN,
        ReportStatus::Pending => PENDING,
        ReportStatus::Unreadable => UNREADABLE,
    }
}

fn rendered(report: &Report, explained: &[replay::Why]) -> String {
    let mut lines = vec![];
    for problem in &report.problems {
        lines.push(format!("{}:{}: {}: {}", problem.path, problem.line, problem.code.as_str(), problem.message));
    }
    let pending: Vec<_> = report.items.iter().filter(|item| item.state != State::Valid).collect();
    for item in &pending {
        lines.push(format!("{:<9}  {:<9}  {}", item.state.as_str(), item.kind.as_str(), item.subject));
        if let Some(why) = explained.iter().find(|why| why.subject == item.subject && why.kind == item.kind) {
            let mut written = Vec::new();
            let _ = replay::write_why(why, &mut written);
            lines.extend(String::from_utf8_lossy(&written).lines().map(str::to_owned));
        }
    }
    for path in &report.leftover {
        lines.push(trf!("leftover   {path}", "sobrante   {path}"));
    }
    lines.push(match report.status {
        ReportStatus::Clean => tr!("Everything is validated.", "Todo está validado.").to_owned(),
        ReportStatus::Pending => {
            let (missing, all) = (pending.len(), report.items.len());
            trf!("{missing} of {all} validations are missing.", "Faltan {missing} de {all} validaciones.")
        }
        ReportStatus::Unreadable => tr!("The specs cannot be read.", "Las specs no se pueden leer.").to_owned(),
    });
    lines.iter().map(|line| format!("{line}\n")).collect()
}

fn answered<T>(answer: std::result::Result<T, Problem>, out: &mut dyn Write, then: impl FnOnce(T, &mut dyn Write) -> Result<()>) -> Result<i32> {
    match answer {
        Ok(value) => {
            then(value, out)?;
            Ok(CLEAN)
        }
        Err(problem) => {
            writeln!(out, "{}: {}", problem.code.as_str(), problem.message)?;
            Ok(UNREADABLE)
        }
    }
}

pub(crate) enum Outcome {
    Passed,
    Failed,
    TimedOut,
    NotRunnable,
}

pub(crate) struct Limits {
    pub time: Duration,
    pub output: usize,
}

static RUNNING_GROUP: AtomicI32 = AtomicI32::new(0);

extern "C" fn interrupted(signal: libc::c_int) {
    let group = RUNNING_GROUP.load(Ordering::SeqCst);
    if group > 0 {
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
    unsafe { libc::_exit(128 + signal) };
}

/// While it lives, interrupting this command also stops the suite it is running.
struct StopsWithUs;

impl StopsWithUs {
    const SIGNALS: [libc::c_int; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

    fn new() -> Self {
        for signal in Self::SIGNALS {
            unsafe { libc::signal(signal, interrupted as *const () as libc::sighandler_t) };
        }
        Self
    }
}

impl Drop for StopsWithUs {
    fn drop(&mut self) {
        for signal in Self::SIGNALS {
            unsafe { libc::signal(signal, libc::SIG_DFL) };
        }
    }
}

/// Runs one command without a shell, from the root, in a process group of its own: at its time
/// limit every process of the group is stopped, not only the one that was started. Its output is
/// copied to `out` up to the output limit and dropped after it.
pub(crate) fn execute(root: &Path, arguments: &[String], limits: &Limits, out: &mut dyn Write) -> Outcome {
    let Some((program, rest)) = arguments.split_first() else { return Outcome::NotRunnable };
    let mut command = Command::new(program);
    command.args(rest).current_dir(root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let Ok(mut child) = command.spawn() else { return Outcome::NotRunnable };
    let group = libc::pid_t::try_from(child.id()).unwrap_or(0);
    RUNNING_GROUP.store(group, Ordering::SeqCst);
    let (sender, chunks) = sync_channel(64);
    forward(child.stdout.take(), sender.clone());
    forward(child.stderr.take(), sender);
    let mut output = Copied { out, room: limits.output, cut: false };
    let started = Instant::now();
    let outcome = loop {
        if !output.take(&chunks, POLL) {
            std::thread::sleep(POLL);
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break Outcome::Passed,
            Ok(Some(_)) => break Outcome::Failed,
            Ok(None) if started.elapsed() < limits.time => {}
            _ => {
                if group > 0 {
                    unsafe { libc::killpg(group, libc::SIGKILL) };
                }
                let _ = child.kill();
                let _ = child.wait();
                break Outcome::TimedOut;
            }
        }
    };
    RUNNING_GROUP.store(0, Ordering::SeqCst);
    let ended = Instant::now();
    while ended.elapsed() < LEFTOVER_OUTPUT_WAIT && output.take(&chunks, POLL) {}
    if output.cut {
        let limit = limits.output;
        let _ = writeln!(output.out, "{}", trf!("(output cut after {limit} bytes)", "(salida cortada a los {limit} bytes)"));
    }
    outcome
}

fn forward(pipe: Option<impl Read + Send + 'static>, chunks: SyncSender<Vec<u8>>) {
    let Some(mut pipe) = pipe else { return };
    std::thread::spawn(move || {
        let mut buffer = [0; 8192];
        while let Ok(read) = pipe.read(&mut buffer) {
            if read == 0 || chunks.send(buffer[..read].to_vec()).is_err() {
                break;
            }
        }
    });
}

struct Copied<'a> {
    out: &'a mut dyn Write,
    room: usize,
    cut: bool,
}

impl Copied<'_> {
    /// Copies what arrives within `wait`, and says whether more can still arrive.
    fn take(&mut self, chunks: &Receiver<Vec<u8>>, wait: Duration) -> bool {
        match chunks.recv_timeout(wait) {
            Ok(chunk) => self.copy(&chunk),
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
        loop {
            match chunks.try_recv() {
                Ok(chunk) => self.copy(&chunk),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    fn copy(&mut self, chunk: &[u8]) {
        let kept = chunk.len().min(self.room);
        let _ = self.out.write_all(&chunk[..kept]);
        self.room -= kept;
        self.cut |= kept < chunk.len();
    }
}

fn run_suites(root: &Path, project: &Project, component: &str, suite: Option<&str>, force: bool, written: &mut Vec<String>, out: &mut dyn Write) -> Result<i32> {
    let plan = match project.plan(component, suite) {
        Ok(plan) => plan,
        Err(problem) => return answered(Err::<(), _>(problem), out, |(), _| Ok(())),
    };
    let validated: Vec<String> = match force {
        true => vec![],
        false => project.report(None).items.into_iter().filter(|item| item.kind == Kind::Suite && item.state == State::Valid).map(|item| item.subject).collect(),
    };
    let mut failed = false;
    let _stops_with_us = StopsWithUs::new();
    for step in plan {
        let suite = format!("{}/{}", step.component, step.suite);
        if validated.contains(&suite) {
            writeln!(out, "{}", trf!("{suite}: already validated", "{suite}: ya validada"))?;
            continue;
        }
        let command = step.arguments.join(" ");
        writeln!(out, "{suite}: {command}")?;
        out.flush()?;
        let limits = Limits { time: Duration::from_secs(u64::from(step.timeout_minutes) * 60), output: OUTPUT_LIMIT };
        match execute(root, &step.arguments, &limits, out) {
            Outcome::Passed => match project.suite_passed(&step.component, &step.suite) {
                Ok(entry) => {
                    if !stored(root, &entry, out)? {
                        return Ok(UNREADABLE);
                    }
                    written.push(entry.path);
                    writeln!(out, "{}", trf!("{suite}: recorded", "{suite}: registrada"))?;
                }
                Err(problem) => return answered(Err::<(), _>(problem), out, |(), _| Ok(())),
            },
            Outcome::Failed => {
                failed = true;
                writeln!(out, "{}", trf!("{suite}: failed, nothing recorded", "{suite}: falló, no se registra nada"))?;
            }
            Outcome::TimedOut => {
                failed = true;
                let minutes = step.timeout_minutes;
                writeln!(out, "{}", trf!("{suite}: stopped after {minutes} minutes, nothing recorded", "{suite}: detenida a los {minutes} minutos, no se registra nada"))?;
            }
            Outcome::NotRunnable => {
                writeln!(out, "{}", trf!("{suite}: its command cannot be run", "{suite}: su comando no se puede ejecutar"))?;
                return Ok(UNREADABLE);
            }
        }
    }
    Ok(if failed { PENDING } else { CLEAN })
}

const FAILURE_LINES: usize = 200;

/// The last lines of what a command printed.
fn last_lines(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(FAILURE_LINES)..].iter().map(|line| format!("{line}\n")).collect()
}

fn limits(minutes: u32) -> Limits {
    Limits { time: Duration::from_secs(u64::from(minutes) * 60), output: OUTPUT_LIMIT }
}

/// One command and the suites that share it, exactly.
#[derive(Debug, PartialEq, Eq)]
struct SharedRun {
    arguments: Vec<String>,
    timeout_minutes: u32,
    suites: Vec<(String, String)>,
}

/// Runs whose arguments are exactly the same become one, with the longest time limit of them, in
/// the order of the first suite of each.
fn shared_runs(runs: Vec<Run>) -> Vec<SharedRun> {
    let mut shared: Vec<SharedRun> = vec![];
    for run in runs {
        match shared.iter_mut().find(|candidate| candidate.arguments == run.arguments) {
            Some(found) => {
                found.timeout_minutes = found.timeout_minutes.max(run.timeout_minutes);
                found.suites.push((run.component, run.suite));
            }
            None => shared.push(SharedRun { arguments: run.arguments, timeout_minutes: run.timeout_minutes, suites: vec![(run.component, run.suite)] }),
        }
    }
    shared
}

/// Runs every distinct command of the suites whose ledger entry is missing or stale once, and
/// records each suite of a command that passed. The commands of the component that owns the rest of
/// the repository run last: a check of the whole repository among them reads the other entries.
fn run_pending(root: &Path, project: &Project, written: &mut Vec<String>, out: &mut dyn Write) -> Result<i32> {
    let mut steps = vec![];
    for item in project.report(None).items.iter().filter(|item| item.kind == Kind::Suite && item.state != State::Valid) {
        let Some((component, suite)) = item.subject.split_once('/') else { continue };
        match project.plan(component, Some(suite)) {
            Ok(plan) => steps.extend(plan),
            Err(problem) => return answered(Err::<(), _>(problem), out, |(), _| Ok(())),
        }
    }
    if steps.is_empty() {
        writeln!(out, "{}", tr!("Every suite is recorded.", "Todas las suites están registradas."))?;
        return Ok(CLEAN);
    }
    let _stops_with_us = StopsWithUs::new();
    let mut failed = false;
    let rest = project.components().iter().find(|component| component.owns_rest).map(|component| component.id.as_str());
    let mut runs = shared_runs(steps);
    runs.sort_by_key(|run| run.suites.iter().any(|(component, _)| Some(component.as_str()) == rest));
    for run in runs {
        let mut output = vec![];
        let outcome = execute(root, &run.arguments, &limits(run.timeout_minutes), &mut output);
        for (component, suite) in &run.suites {
            let subject = format!("{component}/{suite}");
            match outcome {
                Outcome::Passed => match project.suite_passed(component, suite) {
                    Ok(entry) => {
                        if !stored(root, &entry, out)? {
                            return Ok(UNREADABLE);
                        }
                        written.push(entry.path);
                        writeln!(out, "{}", trf!("{subject}: met", "{subject}: cumple"))?;
                    }
                    Err(problem) => return answered(Err::<(), _>(problem), out, |(), _| Ok(())),
                },
                Outcome::Failed => writeln!(out, "{}", trf!("{subject}: unmet", "{subject}: no cumple"))?,
                Outcome::TimedOut => {
                    let minutes = run.timeout_minutes;
                    writeln!(out, "{}", trf!("{subject}: unmet, stopped after {minutes} minutes", "{subject}: no cumple, detenida a los {minutes} minutos"))?;
                }
                Outcome::NotRunnable => {
                    writeln!(out, "{}", trf!("{subject}: its command cannot be run", "{subject}: su comando no se puede ejecutar"))?;
                    return Ok(UNREADABLE);
                }
            }
        }
        if matches!(outcome, Outcome::Failed | Outcome::TimedOut) {
            failed = true;
            write!(out, "{}", last_lines(&output))?;
        }
    }
    Ok(if failed { PENDING } else { CLEAN })
}

/// Commits the ledger entries a run wrote, and nothing else, and pushes the commit when the branch
/// has an upstream of its own name.
fn commit_ledger(root: &Path, written: &[String], out: &mut dyn Write) -> Result<i32> {
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(root).args(args).stdin(Stdio::null()).output().context(tr!("git is not installed", "git no está instalado"));
    let mut add = vec!["add", "--"];
    add.extend(written.iter().map(String::as_str));
    let message = match written.len() {
        1 => "Record a suite in the specs ledger".to_owned(),
        count => format!("Record {count} suites in the specs ledger"),
    };
    let mut commit = vec!["commit", "--quiet", "--only", "-m", message.as_str(), "--"];
    commit.extend(written.iter().map(String::as_str));
    for args in [add, commit] {
        let done = git(&args)?;
        if !done.status.success() {
            writeln!(out, "{}", tr!("git could not commit the ledger entries; they are written but not committed", "git no pudo hacer commit de las entradas del ledger; están escritas pero sin commit"))?;
            out.write_all(&done.stderr)?;
            return Ok(UNREADABLE);
        }
    }
    writeln!(out, "{}", tr!("Committed the ledger entries it wrote.", "Commit hecho con las entradas del ledger que escribió."))?;
    let branch = git(&["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    let upstream = git(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"])?;
    let (branch, upstream) = (String::from_utf8_lossy(&branch.stdout).trim().to_owned(), String::from_utf8_lossy(&upstream.stdout).trim().to_owned());
    let Some(remote) = upstream.strip_suffix(&format!("/{branch}")).filter(|remote| !branch.is_empty() && !remote.is_empty()) else {
        return Ok(CLEAN);
    };
    let pushed = git(&["push", "--quiet", remote, &format!("HEAD:{branch}")])?;
    if !pushed.status.success() {
        writeln!(out, "{}", tr!("git could not push the commit of the ledger", "git no pudo subir el commit del ledger"))?;
        out.write_all(&pushed.stderr)?;
        return Ok(UNREADABLE);
    }
    writeln!(out, "{}", trf!("Pushed it to {upstream}.", "Subido a {upstream}."))?;
    Ok(CLEAN)
}

fn record(root: &Path, project: &Project, subject: &str, kind: RecordKind, verdict: RecordVerdict, evidence: &[PathBuf], out: &mut dyn Write) -> Result<i32> {
    let mut files = vec![];
    for path in evidence {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        files.push(Evidence { name, bytes: std::fs::read(path).with_context(|| path.display().to_string())? });
    }
    let kind = match kind {
        RecordKind::Adequate => Kind::Adequate,
        RecordKind::Judged => Kind::Judged,
        RecordKind::Reference => Kind::Reference,
        RecordKind::Composition => {
            writeln!(out, "{}", tr!("not_available_for_engine: `--kind composition` judges a parent rule of a Probata project; Alondra's own spec engine has none", "not_available_for_engine: `--kind composition` juzga una regla madre de un proyecto Probata; el motor de specs propio de Alondra no las tiene"))?;
            return Ok(UNREADABLE);
        }
    };
    let verdict = match verdict {
        RecordVerdict::Met => Verdict::Met,
        RecordVerdict::Unmet => Verdict::Unmet,
    };
    match project.verdict(subject, kind, verdict, &files) {
        Ok(entry) if stored(root, &entry, out)? => {
            writeln!(out, "{}", entry.path)?;
            Ok(CLEAN)
        }
        Ok(_) => Ok(UNREADABLE),
        Err(problem) => answered(Err::<(), _>(problem), out, |(), _| Ok(())),
    }
}

/// The settings of the project at `root`, or why they cannot be read.
fn settings_at(root: &Path) -> Result<Result<alondra_spec_engine::Settings, Vec<Problem>>> {
    match std::fs::read(root.join(SETTINGS_PATH)) {
        Ok(bytes) => Ok(read_settings(Some(&bytes))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(read_settings(None)),
        Err(error) => Err(error).with_context(|| SETTINGS_PATH.to_owned()),
    }
}

/// Joins their version of a ledger entry into ours and writes it over ours, in the ledger format
/// the `alondra.toml` of the checkout at `root` declares: git runs a merge driver at the top of the
/// checkout. A version or settings that cannot be read leave ours untouched and end with 1, which
/// git takes as a conflict.
fn merge_ledger(root: &Path, ours: &Path, theirs: &Path, path: &str, out: &mut dyn Write) -> Result<i32> {
    let format = match settings_at(root)? {
        Ok(settings) if settings.specs.engine == Engine::Probata => return probata_project::not_available("merge-ledger", false, out),
        Ok(settings) => settings.format,
        Err(problems) => {
            for problem in problems {
                writeln!(out, "{}: {}: {}", problem.code.as_str(), problem.path, problem.message)?;
            }
            return Ok(NOT_JOINED);
        }
    };
    let our_bytes = std::fs::read(ours).with_context(|| ours.display().to_string())?;
    let their_bytes = std::fs::read(theirs).with_context(|| theirs.display().to_string())?;
    match join_entries(path, format, &our_bytes, &their_bytes) {
        Ok(joined) => {
            if joined != our_bytes {
                std::fs::write(ours, joined).with_context(|| ours.display().to_string())?;
            }
            Ok(CLEAN)
        }
        Err(problem) => {
            writeln!(out, "{}: {}: {}", problem.code.as_str(), problem.path, problem.message)?;
            Ok(NOT_JOINED)
        }
    }
}

/// Registers `program` as the merge driver of the ledger in the clone that holds `folder`. A program
/// that does not answer `spec merge-ledger` is refused and the configuration stays as it was.
fn register_merge_driver(folder: &Path, program: &Path, out: &mut dyn Write) -> Result<i32> {
    if let Ok(root) = repository_root(folder)
        && let Ok(Ok(settings)) = settings_at(&root)
        && settings.specs.engine == Engine::Probata
    {
        return probata_project::not_available("register-merge-driver", false, out);
    }
    let answers = Command::new(program).args(["spec", "merge-ledger", "--help"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success());
    if !answers {
        let program = program.display();
        writeln!(out, "{}", trf!("invalid_driver: {program}: it does not exist or does not answer `spec merge-ledger`, nothing was registered", "invalid_driver: {program}: no existe o no responde a `spec merge-ledger`, no se registró nada"))?;
        return Ok(NOT_JOINED);
    }
    let driver = format!("{} spec merge-ledger %O %A %B %P", shell_word(&program.display().to_string()));
    for (key, value) in [("merge.alondra-ledger.name", "Join the entries of the specs ledger"), ("merge.alondra-ledger.driver", driver.as_str())] {
        let status = Command::new("git").arg("-C").arg(folder).args(["config", key, value]).status().context(tr!("git is not installed", "git no está instalado"))?;
        if !status.success() {
            bail!(tr!("git could not write its configuration here", "git no pudo escribir su configuración aquí"));
        }
    }
    Ok(CLEAN)
}

/// A word the shell git runs the driver with reads back as the same path.
fn shell_word(path: &str) -> String {
    match path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+@:,=~".contains(c)) {
        true => path.to_owned(),
        false => format!("'{}'", path.replace('\'', "'\\''")),
    }
}

/// Writes a ledger entry and says so, or says why it was refused.
fn stored(root: &Path, entry: &Entry, out: &mut dyn Write) -> Result<bool> {
    let written = write_entry(root, entry)?;
    if !written {
        let (code, path) = (Code::PathOutsideRepository.as_str(), &entry.path);
        writeln!(out, "{}", trf!("{code}: {path}: it is reached through a link, nothing was written", "{code}: {path}: se llega por un enlace, no se escribió nada"))?;
    }
    Ok(written)
}

/// Writes a ledger entry without following a link: a folder on its way or a file in its place
/// that is a link is refused, so nothing outside the checkout is ever written.
fn write_entry(root: &Path, entry: &Entry) -> Result<bool> {
    let mut folders: Vec<&str> = entry.path.split('/').collect();
    let Some(name) = folders.pop() else { return Ok(false) };
    let mut folder = root.to_path_buf();
    for part in folders {
        folder.push(part);
        match std::fs::symlink_metadata(&folder) {
            Ok(found) if found.is_dir() => {}
            Ok(_) => return Ok(false),
            Err(_) => std::fs::create_dir(&folder)?,
        }
    }
    let target = folder.join(name);
    if std::fs::symlink_metadata(&target).is_ok_and(|found| !found.is_file()) {
        return Ok(false);
    }
    let staged = folder.join(format!(".{name}.{}", std::process::id()));
    std::fs::OpenOptions::new().write(true).create_new(true).open(&staged)?.write_all(&entry.bytes)?;
    std::fs::rename(staged, target)?;
    Ok(true)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod lint_tests;
#[cfg(test)]
mod replay_tests;

fn migrate_here(checkout: &Checkout, project: &Project, report: Option<&Path>, dry_run: bool, branch: bool, json: bool, out: &mut dyn Write) -> Result<i32> {
    let pending = project.report(None);
    if dry_run {
        return migrate_dry(checkout, project, &pending, report, json, out);
    }
    if pending.status != ReportStatus::Clean && !branch {
        writeln!(out, "{}", tr!("Validate everything before migrating: the migration starts from specs with nothing left to validate.", "Valida todo antes de migrar: la migración parte de specs sin nada por validar."))?;
        write!(out, "{}", rendered(&pending, &[]))?;
        return Ok(exit_code(pending.status));
    }
    let migration = migrate::migrate(project, checkout);
    if !migration.report.unconverted.is_empty() {
        return not_convertible(&migration.report, report, json, out);
    }
    let (carried, left) = migrate::judgments(project, &migration.report);
    for path in &migration.removes {
        std::fs::remove_file(checkout.root.join(path)).with_context(|| path.clone())?;
    }
    for (path, bytes) in &migration.writes {
        let target = checkout.root.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, bytes).with_context(|| path.clone())?;
        if migration.executables.contains(path) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).with_context(|| path.clone())?;
        }
    }
    let mut summary = migration.report.to_json();
    if branch {
        summary["pending_before"] = serde_json::json!(pending.items.len());
    }
    let specs = checkout.root.join(&project.settings().specs.dir);
    let workspace = probata::read(&probata::Source::Folder, &[specs], &checkout.root);
    let checked: Vec<serde_json::Value> = match &workspace {
        Ok(workspace) => workspace
            .check()
            .iter()
            .map(diagnostic_json)
            .collect(),
        Err(error) => vec![serde_json::json!({ "error": true, "code": "unreadable_specs", "file": "", "line": 0, "message": error })],
    };
    let failed = checked.iter().any(|found| found["error"] == true);
    summary["probata_check"] = serde_json::json!(checked);
    let mut moved = vec![];
    if let (Ok(workspace), false) = (&workspace, failed) {
        for judgment in &carried {
            let args = probata::verify::JudgeArgs {
                reference: judgment.to.clone(),
                kind: "judgment".to_owned(),
                verdict: "met".to_owned(),
                reasoning: format!("Carried from Alondra's ledger, met at {}: the migration left its text and evidence as they were", judgment.old),
                nearest_wrong: None,
                method: Some(judgment.method.to_owned()),
                by: Some("agent".to_owned()),
                ..Default::default()
            };
            moved.push(match workspace.judge(&checkout.root, &args) {
                Ok(judged) => serde_json::json!({ "from": judgment.from, "to": judgment.to, "old": judgment.old, "new": judged.fingerprint, "recorded": judged.recorded }),
                Err(error) => serde_json::json!({ "from": judgment.from, "to": judgment.to, "old": judgment.old, "error": error }),
            });
        }
    }
    let adequate = project.specs().iter().flat_map(|loaded| loaded.spec.scenarios.iter().map(move |scenario| format!("{}/{}", loaded.spec.id, scenario.id))).filter(|subject| !project.records(subject, Kind::Adequate).is_empty()).count();
    summary["judgments"] = serde_json::json!({ "carried": moved, "left": left, "adequate_not_kept": adequate });
    if let Some(report) = report {
        std::fs::write(report, serde_json::to_string_pretty(&summary)?)?;
    }
    match json {
        true => writeln!(out, "{}", serde_json::to_string_pretty(&summary)?)?,
        false => {
            let count = |key: &str| summary[key].as_array().map(Vec::len).unwrap_or(0);
            writeln!(out, "{} {}", migration.writes.len(), tr!("files written", "ficheros escritos"))?;
            writeln!(out, "{} {}", migration.removes.len(), tr!("files removed", "ficheros borrados"))?;
            if branch {
                writeln!(out, "pending_before: {}", pending.items.len())?;
            }
            for key in ["rules", "split", "reserved_removed", "decisions", "marks", "implements", "unmarked", "two_owners", "dropped", "untested", "probata_check"] {
                writeln!(out, "{key}: {}", count(key))?;
            }
            writeln!(out, "judgments carried: {}, left: {}, adequate not kept: {}", moved.len(), summary["judgments"]["left"].as_array().map(Vec::len).unwrap_or(0), adequate)?;
            for found in checked.iter().filter(|found| found["error"] == true) {
                writeln!(out, "{}:{}: {}: {}", found["file"].as_str().unwrap_or_default(), found["line"], found["code"].as_str().unwrap_or_default(), found["message"].as_str().unwrap_or_default())?;
            }
        }
    }
    Ok(if failed { PENDING } else { CLEAN })
}

/// The migration stopped before it writes: the doc strings whose text it cannot keep as it is.
fn not_convertible(migration: &migrate::Report, report: Option<&Path>, json: bool, out: &mut dyn Write) -> Result<i32> {
    let summary = serde_json::to_string_pretty(&migration.to_json())?;
    if let Some(report) = report {
        std::fs::write(report, &summary)?;
    }
    if json {
        writeln!(out, "{summary}")?;
        return Ok(PENDING);
    }
    writeln!(out, "{}", tr!("Nothing was migrated. Write these doc strings as steps first:", "No se ha migrado nada. Escribe antes como pasos estos bloques de texto:"))?;
    for left in &migration.unconverted {
        writeln!(out, "{}:{}: {}: {}", left.path, left.line, left.subject, left.why)?;
    }
    Ok(PENDING)
}

fn migrate_back(root: &Path, paths: Vec<String>, commit: &str, report: Option<&Path>, json: bool, out: &mut dyn Write, history: &dyn history::History) -> Result<i32> {
    let before = history.files(&format!("{commit}^"))?;
    let project = match load(&*before) {
        Ok(project) => project,
        Err(problems) => {
            write!(out, "{}", rendered(&Report::unreadable(problems), &[]))?;
            return Ok(UNREADABLE);
        }
    };
    let forward = migrate::migrate(&project, &*before);
    let root = root.canonicalize()?;
    let checkout = Checkout { remembered: digests::Remembered::open(&root), root, paths };
    let settings = project.settings();
    let undone = back::back(&*before, &forward, &checkout, &settings.specs.dir, &settings.decisions.dir, &today());
    for path in &undone.removes {
        match std::fs::remove_file(checkout.root.join(path)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error).with_context(|| path.clone()),
            _ => {}
        }
    }
    for (path, bytes) in &undone.writes {
        let target = checkout.root.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, bytes).with_context(|| path.clone())?;
    }
    let summary = serde_json::json!({ "written": undone.writes.len(), "removed": undone.removes.len(), "converted": undone.converted });
    if let Some(report) = report {
        std::fs::write(report, serde_json::to_string_pretty(&summary)?)?;
    }
    match json {
        true => writeln!(out, "{}", serde_json::to_string_pretty(&summary)?)?,
        false => {
            writeln!(out, "{} {}", undone.writes.len(), tr!("files written", "ficheros escritos"))?;
            writeln!(out, "{} {}", undone.removes.len(), tr!("files removed", "ficheros borrados"))?;
            for entry in &undone.converted {
                writeln!(out, "{}: {}", entry["path"].as_str().unwrap_or_default(), entry["why"].as_str().unwrap_or_default())?;
            }
        }
    }
    Ok(CLEAN)
}

/// Today's date as `YYYY-MM-DD`, in UTC.
fn today() -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_secs() / 86_400).unwrap_or(0) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn diagnostic_json(found: &probata::diag::Diagnostic) -> serde_json::Value {
    serde_json::json!({ "error": found.severity == probata::diag::Severity::Error, "code": found.code, "file": found.file, "line": found.pos.line, "message": found.message })
}

/// The migration computed and read by Probata in memory: nothing is written and nothing waits for
/// a clean validation, so a repository can be rehearsed as it is.
/// What `analyze` gives with the extensions the migration would install beside the project's own,
/// in a folder of its own, removed afterwards: dry runs of one process never share it.
#[expect(clippy::disallowed_methods, reason = "The dry run removes this private directory before it returns.")]
fn with_extensions<T>(checkout: &Checkout, migration: &migrate::Migration, analyze: impl FnOnce(&Path) -> T) -> Result<T> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!("alondra-migrate-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let written = (|| -> Result<()> {
        let existing = checkout.paths().into_iter().filter(|path| path.starts_with("extensions/")).filter_map(|path| Some((path.clone(), checkout.read(&path)?)));
        let installed = migration.writes.iter().filter(|(path, _)| path.starts_with("extensions/")).map(|(path, bytes)| (path.clone(), bytes.clone()));
        for (path, bytes) in existing.chain(installed) {
            let target = root.join(&path);
            std::fs::create_dir_all(target.parent().unwrap_or(&root))?;
            std::fs::write(target, bytes)?;
        }
        Ok(())
    })();
    let found = written.map(|()| analyze(&root));
    let _ = std::fs::remove_dir_all(&root);
    found
}

fn migrate_dry(checkout: &Checkout, project: &Project, pending: &Report, report: Option<&Path>, json: bool, out: &mut dyn Write) -> Result<i32> {
    let migration = migrate::migrate(project, checkout);
    if !migration.report.unconverted.is_empty() {
        return not_convertible(&migration.report, report, json, out);
    }
    let (carried, left) = migrate::judgments(project, &migration.report);
    let specs = format!("{}/", project.settings().specs.dir);
    let mut sources: Vec<(String, String)> = checkout
        .paths()
        .into_iter()
        .chain(migration.writes.keys().cloned())
        .filter(|path| path.starts_with(&specs) && !migration.removes.contains(path) && [".feature", ".toml", ".md"].iter().any(|end| path.ends_with(end)))
        .filter_map(|path| {
            let bytes = migration.writes.get(&path).cloned().or_else(|| checkout.read(&path))?;
            Some((path, String::from_utf8_lossy(&bytes).into_owned()))
        })
        .collect();
    sources.sort();
    sources.dedup_by(|a, b| a.0 == b.0);
    let diagnostics = match migration.report.installed.is_empty() {
        true => probata::analyze_at(&sources, &checkout.root).1,
        false => with_extensions(checkout, &migration, |root| probata::analyze_at(&sources, root).1)?,
    };
    let checked: Vec<serde_json::Value> = diagnostics.iter().map(diagnostic_json).collect();
    let failed = checked.iter().any(|found| found["error"] == true);
    let mut summary = migration.report.to_json();
    summary["probata_check"] = serde_json::json!(checked);
    summary["pending_before"] = serde_json::json!(pending.items.len());
    summary["judgments"] = serde_json::json!({ "would_carry": carried.iter().map(|judgment| serde_json::json!({ "from": judgment.from, "to": judgment.to, "old": judgment.old })).collect::<Vec<_>>(), "left": left });
    if let Some(report) = report {
        std::fs::write(report, serde_json::to_string_pretty(&summary)?)?;
    }
    match json {
        true => writeln!(out, "{}", serde_json::to_string_pretty(&summary)?)?,
        false => {
            let count = |key: &str| summary[key].as_array().map(Vec::len).unwrap_or(0);
            writeln!(out, "{} {}", migration.writes.len(), tr!("files to write", "ficheros por escribir"))?;
            writeln!(out, "{} {}", migration.removes.len(), tr!("files to remove", "ficheros por borrar"))?;
            writeln!(out, "pending_before: {}", pending.items.len())?;
            for key in ["rules", "split", "reserved_removed", "decisions", "marks", "implements", "unmarked", "two_owners", "dropped", "untested", "edited", "probata_check"] {
                writeln!(out, "{key}: {}", count(key))?;
            }
            writeln!(out, "judgments that would carry: {}, left: {}", carried.len(), left.len())?;
            for found in checked.iter().filter(|found| found["error"] == true) {
                writeln!(out, "{}:{}: {}: {}", found["file"].as_str().unwrap_or_default(), found["line"], found["code"].as_str().unwrap_or_default(), found["message"].as_str().unwrap_or_default())?;
            }
        }
    }
    Ok(if failed { PENDING } else { CLEAN })
}
