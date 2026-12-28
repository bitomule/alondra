// implements: antigravity
use super::*;
use crate::test_support::Directory;
use alondra_core::accounts::AccountId;
use alondra_core::antigravity_account::{Launch, Settings};
use std::collections::BTreeMap;

#[path = "antigravity_account_tests/antigravity_accounts_tests.rs"]
mod antigravity_accounts_tests;
#[path = "antigravity_account_tests/antigravity_keys_tests.rs"]
mod antigravity_keys_tests;
#[path = "antigravity_account_tests/antigravity_sessions_tests.rs"]
mod antigravity_sessions_tests;
#[path = "antigravity_account_tests/antigravity_usage_tests.rs"]
mod antigravity_usage_tests;

/// A fake `agy` written for the test: it answers `--version`, the ACP methods a check sends, and
/// `-p /usage`, as `FAKE_AGY` (a JSON object in its environment) says, and records every request
/// to `FAKE_AGY_TRACE`. A prompt fails the test. `silent` names a call it never answers: a fault a
/// test injects, not something `agy` is known to do.
const FAKE_AGY: &str = r#"#!/usr/bin/python3
import json, os, signal, sys
behaviour = json.loads(os.environ.get('FAKE_AGY', '{}'))
trace = os.environ['FAKE_AGY_TRACE']
def record(entry):
    with open(trace, 'a') as out: out.write(json.dumps(entry) + '\n')
record({'argv': sys.argv[1:], 'env': {k: v for k, v in os.environ.items() if k not in ('FAKE_AGY', 'FAKE_AGY_TRACE')}})
if behaviour.get('silent') == sys.argv[1]: signal.pause()
if sys.argv[1:] == ['--version']:
    print(behaviour.get('version', '1.5.14')); sys.exit(0)
if sys.argv[1:3] == ['-p', '/usage']:
    print(json.dumps(behaviour['usage'])); sys.exit(behaviour.get('usage_exit', 0))
assert sys.argv[1] == 'acp', sys.argv
levels = {'gemini-4-neon': ['low', 'medium', 'high', 'extra'], 'gemini-4-carbon': ['low', 'medium', 'high']}
def options(model):
    return [{'id': 'model', 'category': 'model', 'type': 'select', 'currentValue': model, 'options': [{'value': m, 'name': m.replace('-', ' ').title()} for m in levels]},
            {'id': 'thought_level', 'category': 'thought_level', 'type': 'select', 'currentValue': 'medium', 'options': [{'value': l, 'name': l.title()} for l in levels[model]]}]
authenticated = False
for line in sys.stdin:
    request = json.loads(line)
    record({'method': request.get('method'), 'params': request.get('params')})
    method = request.get('method')
    if 'id' not in request: continue
    def answer(result=None, error=None):
        reply = {'jsonrpc': '2.0', 'id': request['id']}
        if error is not None: reply['error'] = {'code': error, 'message': 'refused'}
        else: reply['result'] = result
        print(json.dumps(reply), flush=True)
    if method == 'initialize':
        answer({'protocolVersion': behaviour.get('protocol', 1), 'agentInfo': {'name': behaviour.get('agent', 'Antigravity ACP Server'), 'version': '1.5.14'},
                'agentCapabilities': {'sessionCapabilities': {'resume': {}, 'close': {}}}, 'authMethods': []})
    elif method == 'authenticate':
        if behaviour.get('authenticate') == 'refuse': answer(error=-32000)
        elif behaviour.get('authenticate') == 'fail': answer(error=-32603)
        else: authenticated = True; answer({})
    elif method == 'session/new':
        if behaviour.get('signed_in', True) or authenticated:
            print(json.dumps({'jsonrpc': '2.0', 'method': 'session/update', 'params': {'update': {'sessionUpdate': 'available_commands_update'}}}), flush=True)
            answer({'sessionId': 'probe-session', 'configOptions': options('gemini-4-carbon')})
        else: answer(error=-32000)
    elif method == 'session/set_config_option':
        answer({'configOptions': options(request['params']['value'])})
    elif method == 'session/close':
        answer({})
    else:
        record({'unexpected': method}); answer(error=-32601)
"#;

/// The time a fake `agy` has to answer when the test is not about that time: one that is late
/// because the machine is busy is still read.
const PATIENT: Limits = Limits { version: Duration::from_secs(300), probe: Duration::from_secs(300), close: Duration::from_secs(300) };
/// The time a fake `agy` that never answers has.
const BRIEF: Duration = Duration::from_millis(1);

fn check(probe: &ProbeSpec) -> CheckReport {
    check_within(probe, &PATIENT)
}

fn usage(probe: &ProbeSpec) -> Result<UsageOutcome, String> {
    usage_within(probe, &PATIENT)
}

struct Fake {
    _root: Directory,
    root: PathBuf,
    executable: PathBuf,
    trace: PathBuf,
}

impl Fake {
    fn new() -> Self {
        let root = Directory::new();
        let base = root.to_path_buf();
        fs::create_dir_all(&base).unwrap();
        let executable = base.join("agy");
        fs::write(&executable, FAKE_AGY).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        fs::create_dir_all(base.join("probe")).unwrap();
        Fake { trace: base.join("trace.jsonl"), executable, root: base, _root: root }
    }

    fn probe(&self, access: Access, behaviour: Value, folder: Option<&Path>, key: Option<&str>) -> ProbeSpec {
        let inherited: BTreeMap<String, String> = [("PATH", "/usr/bin:/bin"), ("GEMINI_API_KEY", "inherited-must-not-reach"), ("GOOGLE_API_KEY", "inherited-must-not-reach")].into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
        let settings = Settings { access, project: access.takes_project().then(|| "demo-project".into()), ..Settings::default() };
        let mut launch: Launch = antigravity::launch(&inherited, &self.root, &settings, folder, key, true);
        launch.environment.insert("FAKE_AGY".into(), behaviour.to_string());
        launch.environment.insert("FAKE_AGY_TRACE".into(), self.trace.display().to_string());
        ProbeSpec { executable: self.executable.clone(), launch, directory: self.root.join("probe"), access }
    }

    fn trace(&self) -> Vec<Value> {
        fs::read_to_string(&self.trace).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    fn methods(&self) -> Vec<String> {
        self.trace().iter().filter_map(|entry| entry["method"].as_str().map(str::to_owned)).collect()
    }
}

fn work() -> AccountKey {
    AccountKey::new(Provider::Antigravity, AccountId::parse("work").unwrap())
}

#[test]
fn an_agy_that_does_not_answer_in_time_cannot_be_checked() {
    let fake = Fake::new();
    let mute = check_within(&fake.probe(Access::Google, json!({"silent": "--version"}), None, None), &Limits { version: BRIEF, ..PATIENT });
    assert_eq!((mute.version, mute.check), (None, Check::Unavailable(Unavailable::Failed)));
    let stuck = check_within(&fake.probe(Access::Google, json!({"silent": "acp"}), None, None), &Limits { probe: BRIEF, ..PATIENT });
    assert_eq!((stuck.version, stuck.check), (Some(Version(1, 5, 14)), Check::Unavailable(Unavailable::Failed)));
    let unread = usage_within(&fake.probe(Access::Google, json!({"silent": "-p"}), None, None), &Limits { probe: BRIEF, ..PATIENT });
    assert!(unread.is_err_and(|why| why.contains("timed out")));
}
