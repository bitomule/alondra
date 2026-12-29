// implements: antigravity
//! The host contract on the Antigravity host: `antigravity_host_test` runs it on the real Antigravity
//! host with the fake agy and `provider_antigravity_test` on the Antigravity host model, and both
//! must send the sequence the contract pins. Antigravity runs no orchestrator, so its host is driven
//! as a task's: one input, its turn, then the daemon closes the session and the host ends with it.
use crate::Antigravity;
use alondra_agent_protocol::{Execution, Observation, TaskExecution};
use alondra_engine_ports::agent_host::{AgentHost, VerifiedArtifact};
use alondra_engine_ports::agent_workers::{WorkerConfiguration, WorkerProfile};
use alondra_foundation::DataEpoch;
use alondra_provider_host::{BatchHost, HostOwner};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, DirBuilder};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

#[path = "../../../provider-host/host_contract/contract.rs"]
mod contract;
#[path = "../../../test_support.rs"]
mod test_support;

const SESSION: &str = "00000000-0000-4000-8000-00000000c0de";
const TASK: &str = "contract-task";

/// What runs behind the port: the hosts, and the executables a launch names.
struct UnderTest {
    hosts: Arc<dyn AgentHost>,
    host: PathBuf,
    native: PathBuf,
    /// What went wrong behind the port, when a model plays it.
    trouble: Box<dyn Fn() -> Option<String>>,
}

/// The real Antigravity host, Node and host in one executable, with the fake agy run by the pinned
/// Node.
#[cfg(feature = "host_fixture")]
fn under_test(directory: &Path) -> UnderTest {
    let runfile = |variable: &str| {
        PathBuf::from(std::env::var_os("TEST_SRCDIR").expect("Bazel runfiles root"))
            .join(std::env::var_os("TEST_WORKSPACE").expect("Bazel workspace"))
            .join(std::env::var_os(variable).expect("declared rootpath data"))
            .canonicalize()
            .expect("resolve actual declared runfile")
    };
    let native = directory.join("agy.mjs");
    let fake = fs::read_to_string(runfile("FIXTURE_ANTIGRAVITY_NATIVE")).unwrap();
    fs::write(&native, format!("#!{}\n{fake}", runfile("FIXTURE_NODE_RUNTIME").display())).unwrap();
    fs::set_permissions(&native, fs::Permissions::from_mode(0o700)).unwrap();
    UnderTest {
        hosts: Arc::new(alondra_agent_runtime::owned_host::ProcessHosts::new(Default::default())),
        host: runfile("FIXTURE_ANTIGRAVITY_HOST"),
        native,
        trouble: Box::new(|| None),
    }
}

/// The Antigravity host model on the doubled hosts: no process, and files no one runs in place of
/// the executables.
#[cfg(feature = "host_model")]
fn under_test(directory: &Path) -> UnderTest {
    let (hosts, model) = (Arc::new(alondra_engine_doubles::agent_host::InProcessHosts::default()), alondra_antigravity_host_model::AntigravityModel::default());
    hosts.set_serve(model.clone());
    let file = |name: &str| {
        let path = directory.join(name);
        fs::write(&path, format!("the model plays {name}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path.canonicalize().unwrap()
    };
    UnderTest { hosts, host: file("antigravity-host"), native: file("agy.mjs"), trouble: Box::new(move || model.trouble()) }
}

struct TaskOwner {
    epoch: DataEpoch,
}

impl HostOwner for TaskOwner {
    fn owner_generation(&self) -> u64 {
        1
    }
    fn epoch(&self) -> &DataEpoch {
        &self.epoch
    }
    fn host(&self) -> &str {
        "contract-host"
    }
    fn wire_execution(&self) -> Execution {
        Execution::Task(TaskExecution {
            task_id: TASK.into(),
            agent_id: format!("sdk-{TASK}").into(),
            conversation_id: SESSION.into(),
            process_instance_id: "contract-process".into(),
            generation: 1,
        })
    }
}

fn hash(path: &Path) -> String {
    format!("{:x}", Sha256::digest(fs::read(path).unwrap()))
}

fn private_directory(path: &Path) {
    DirBuilder::new().mode(0o700).create(path).unwrap();
}

/// What one host of a node is started with.
struct Setup {
    _directory: test_support::Directory,
    under: UnderTest,
    configuration: WorkerConfiguration,
}

fn setup() -> Setup {
    let directory = test_support::Directory::for_unix_socket();
    private_directory(&directory);
    let (home, hosts, cwd, record) = (directory.join("home"), directory.join("hosts"), directory.join("node"), directory.join("agy-record"));
    for folder in [&home, &hosts, &cwd, &record] {
        private_directory(folder);
    }
    let state = hosts.join("execution");
    private_directory(&state);
    let under = under_test(&directory);
    let mut native_environment = test_support::fixture_environment(&home);
    native_environment.extend(BTreeMap::from([
        ("ALONDRA_FAKE_AGY_RECORD".into(), record.display().to_string()),
        ("ALONDRA_HOME".into(), home.display().to_string()),
        ("ALONDRA_PROVIDER".into(), "antigravity".into()),
        ("ALONDRA_SESSION_ID".into(), "contract-node".into()),
        ("ALONDRA_DOMAIN_CAPABILITY".into(), "contract-capability".into()),
        ("ALONDRA_DOMAIN_PROTOCOL".into(), "2".into()),
    ]));
    let settings = json!({"antigravity": {
        "access": "google",
        "instructions": "You are an Alondra task node.",
        "mcp_servers": {"alondra": {"command": directory.join("alondra").display().to_string(), "args": ["mcp-node"]}},
    }});
    let configuration = WorkerConfiguration {
        artifact: VerifiedArtifact::verify(&under.host, &under.host, &hash(&under.host), &hash(&under.host)).unwrap(),
        state_directory: state,
        host_environment: test_support::fixture_environment(&home),
        native_executable: under.native.clone(),
        native_directory: cwd,
        earlier_directories: Vec::new(),
        native_environment,
        profile_id: "alondra".into(),
        account_id: "default".into(),
        host_release: env!("CARGO_PKG_VERSION").into(),
        io_timeout: Duration::from_secs(60),
        confinement: None,
        hosts: under.hosts.clone(),
        worker: Some(WorkerProfile {
            plugins: Vec::new(),
            settings: settings.as_object().unwrap().clone(),
            model: Some("gemini-4-carbon".into()),
            effort: Some("high".into()),
            disallowed_tools: Vec::new(),
            handoff_context: None,
        }),
    };
    Setup { _directory: directory, under, configuration }
}

/// A clock for the daemon's side that only moves when the case moves it, which none does: no
/// deadline passes while the host and its agy start and answer.
fn held_clock() -> alondra_foundation::clock::VirtualRuntime {
    alondra_foundation::clock::VirtualRuntime::new(0).unwrap()
}

/// What a host sent: the capabilities it announced, and each journaled event from its attach until
/// its agy exited, the session closed once agy ended the prompt.
struct Run {
    capabilities: Vec<String>,
    recorded: contract::Recorded,
}

fn turn() -> Run {
    let clock = held_clock();
    let _held = clock.enter();
    let setup = setup();
    let started = BatchHost::<Antigravity, _>::start_task(TaskOwner { epoch: DataEpoch("contract-epoch".into()) }, &setup.configuration, SESSION, "Write the release notes");
    let mut host = started.unwrap_or_else(|error| panic!("the host did not start: {error:?} ({:?})", (setup.under.trouble)()));
    let capabilities = host.capabilities().to_vec();
    let mut closed = false;
    let announces = host.announces_host_state();
    let recorded = contract::record(announces, || {
        let journaled = host.next_journaled().unwrap_or_else(|error| panic!("{error:?} ({:?})", (setup.under.trouble)()));
        let ended_prompt = matches!(&journaled.observation, Observation::Sdk { payload, .. } if payload.get("method").and_then(Value::as_str) == Some("alondra/promptEnded"));
        if ended_prompt && !closed {
            closed = true;
            host.close().unwrap();
        }
        (journaled.cursor, journaled.observation)
    });
    host.stop().unwrap();
    assert_eq!((setup.under.trouble)(), None);
    Run { capabilities, recorded }
}

/// What the Antigravity host announces in its hello: no `host_state`, so it journals nothing when a
/// client attaches.
const CAPABILITIES: &[&str] = &["streaming_input", "exact_decisions", "owner_attach", "commit_ack", "interrupt", "force_stop", "set_model", "set_permission_mode"];

/// Every event an Antigravity host journals while a turn is offered, agy answers it with one text
/// message and ends the prompt, and the daemon closes the session.
fn pinned_turn() -> Vec<String> {
    contract::pinned(&[
        "1 sdk alondra/sessionReady -",
        "2 sdk alondra/promptSent -",
        "3 sdk session/update -",
        "4 sdk session/update -",
        "5 sdk alondra/promptEnded -",
        "6 process_exited None Some(\"SIGTERM\")",
    ])
}

// spec: fake-hosts/contract/the-antigravity-host-journals-nothing-before-its-session-opens [unit]
#[test]
fn an_antigravity_host_announces_the_capabilities_of_the_real_host_and_journals_nothing_before_its_session_opens() {
    let run = turn();

    assert_eq!(run.capabilities, CAPABILITIES);
    assert!(!run.recorded.announces_host_state);
    assert_eq!(contract::compare(&pinned_turn()[..1], &run.recorded.events[..1]), Ok(()), "the first event is the session the input opened");
}

// spec: fake-hosts/contract/a-whole-turn-on-the-antigravity-host [unit]
#[test]
fn an_antigravity_host_journals_the_same_events_over_a_whole_turn_as_the_contract_pins() {
    let run = turn();

    assert_eq!(contract::compare(&pinned_turn(), &run.recorded.events), Ok(()));
}
