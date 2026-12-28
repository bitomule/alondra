// implements: outside-world
//! The peer is played against the daemon's side of the protocol written with the same codec and
//! the same proofs: if it speaks the real wire, a real owner reads it.

use alondra_agent_protocol::{
    Action, Attach, Body, Command, Fence, Frame, FramedReader, FramedWriter, HostExpectation, PROTOCOL_VERSION, command_digest, owner_proof,
    verify_host_proof,
};
use alondra_agent_runtime::owned_host::{HostLauncher, HostSpawn};
use alondra_scenarios::claude_peer::{Activity, Calm, PeerError, PeerLauncher, Seen, decode_secret, is_expected};
use alondra_scenarios_transcript::Transcript;
use alondra_scenarios_transcript::frames::FrameComparator;
use serde_json::{Value, json};
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Child;
use std::sync::{Arc, Mutex};

const SECRET_HEX: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const INPUT: &str = "11111111-1111-4111-8111-111111111111";
const RECORDED_INPUT: &str = "00000000-0000-4000-8000-000000000101";
const RECORDED_CONVERSATION: &str = "00000000-0000-4000-8000-000000000001";

fn fence() -> Value {
    json!({"profile_id": "profile", "account_id": "account", "data_epoch": "epoch", "host_id": "host"})
}

fn execution() -> Value {
    json!({"task_id": "t1", "agent_id": "agent-t1", "conversation_id": "22222222-2222-4222-8222-222222222222", "process_instance_id": "instance", "generation": 1})
}

fn transcript(prompt: &str) -> Transcript {
    let header = json!({"type": "transcript_start", "provider": "claude", "protocol_version": 1, "sdk_version": "0.3.300", "model": "model-a", "captured_at": "2026-11-15", "scenario": "peer", "origin": "written"});
    let offer = json!({"type": "expect_outbound", "frame": {"protocol_version": 1, "body": {"type": "command", "execution": {"conversation_id": RECORDED_CONVERSATION}, "action": {"type": "offer", "input_id": RECORDED_INPUT, "prompt": prompt}}}});
    let admitted = json!({"type": "emit_inbound", "frame": {"protocol_version": 1, "body": {"type": "receipt", "outcome": {"status": "accepted", "phase": "applied"}}}});
    let started = json!({"type": "emit_inbound", "frame": {"protocol_version": 1, "body": {"type": "event", "observation": {"type": "sdk", "kind": "message", "native": {}, "payload": {"inputId": RECORDED_INPUT, "conversation": RECORDED_CONVERSATION}, "failures": []}}}});
    let exited = json!({"type": "emit_inbound", "frame": {"protocol_version": 1, "body": {"type": "event", "observation": {"type": "process_exited", "exit_code": 0, "signal": null}}}});
    Transcript::parse(&format!("{header}\n{offer}\n{admitted}\n{started}\n{exited}\n")).unwrap()
}

struct Started {
    _directory: tempfile::TempDir,
    seen: Arc<Mutex<Seen>>,
    child: Child,
    socket: PathBuf,
}

impl Drop for Started {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(prompt: &str) -> Started {
    let directory = tempfile::Builder::new().prefix("pe-").tempdir().unwrap();
    let socket = directory.path().canonicalize().unwrap().join("s");
    let bootstrap = json!({
        "socket_path": socket, "host_instance_id": "host-instance", "control_secret": SECRET_HEX,
        "fence": fence(), "execution": execution(),
        "manifest": {"host_release": "0.3.45", "host_sha256": "a".repeat(64), "executable_sha256": "b".repeat(64), "sdk_version": "0.3.300"},
    });
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bootstrap.to_string().as_bytes()).unwrap();
    file.seek(SeekFrom::Start(0)).unwrap();
    let launcher = PeerLauncher::new(transcript(prompt));
    let child = launcher
        .spawn(HostSpawn {
            executable: std::path::Path::new("/bin/sleep"),
            artifact: std::path::Path::new("/bin/sleep"),
            state_dir: directory.path(),
            environment: &Default::default(),
            confinement: None,
            stdin: file,
        })
        .unwrap();
    Started { _directory: directory, seen: launcher.seen.clone(), child, socket }
}

/// The owner's side of the attach: the host's hello, its challenge, the owner's proof and the
/// host's answer, checked as the daemon checks them.
fn attach(started: &Started) -> (FramedReader<UnixStream>, FramedWriter<UnixStream>) {
    let stream = UnixStream::connect(&started.socket).unwrap();
    let mut writer = FramedWriter::new(stream.try_clone().unwrap());
    let mut reader = FramedReader::new(stream);
    let fence: Fence = serde_json::from_value(fence()).unwrap();
    let Body::Hello(hello) = reader.read().unwrap().unwrap().body else { panic!("the host speaks first, with its hello") };
    hello
        .negotiate(&HostExpectation {
            fence: &fence,
            host_release: "0.3.45",
            host_sha256: &"a".repeat(64),
            sdk_version: "0.3.300",
            adoptable_sdk_versions: &["0.3.300"],
            required_capabilities: &["streaming_input"],
        })
        .unwrap();
    let Body::Challenge(challenge) = reader.read().unwrap().unwrap().body else { panic!("then its challenge") };
    let secret = decode_secret(SECRET_HEX).unwrap();
    let mut attach = Attach {
        fence: challenge.fence,
        execution: challenge.execution,
        host_instance_id: challenge.host_instance_id,
        nonce: challenge.nonce,
        owner_generation: 1,
        host_release: "0.3.45".into(),
        host_sha256: "a".repeat(64),
        executable_sha256: challenge.executable_sha256,
        sdk_version: "0.3.300".into(),
        proof: String::new(),
    };
    attach.proof = owner_proof(&secret, &attach).unwrap();
    writer.write(&Frame::new(Body::Attach(attach.clone()))).unwrap();
    let Body::Attached(attached) = reader.read().unwrap().unwrap().body else { panic!("then the proof of the host") };
    verify_host_proof(&secret, &attach, &attached).unwrap();
    (reader, writer)
}

fn offer(prompt: &str) -> Command {
    serde_json::from_value(json!({
        "fence": fence(), "execution": execution(), "command_id": "33333333-3333-4333-8333-333333333333", "deadline_ms": 1,
        "action": {"type": "offer", "input_id": INPUT, "prompt": prompt},
    }))
    .unwrap()
}

#[test]
fn the_peer_answers_a_command_the_transcript_expected_with_the_frames_that_follow_it() {
    let started = start("«user text 1»");
    let (mut reader, mut writer) = attach(&started);
    let command = offer("«user text 1»");
    writer.write(&Frame::new(Body::Command(command.clone()))).unwrap();
    let Body::Receipt(receipt) = reader.read().unwrap().unwrap().body else { panic!("a receipt answers the command") };
    assert_eq!(receipt.command_sha256, command_digest(&command).unwrap());
    let Body::Event(event) = reader.read().unwrap().unwrap().body else { panic!("then the event of the transcript") };
    assert_eq!(event.cursor, 1);
    let event = serde_json::to_value(&event.observation).unwrap();
    assert_eq!(event["payload"], json!({"inputId": INPUT, "conversation": "22222222-2222-4222-8222-222222222222"}), "the ids the transcript recorded are the run's");
    assert!(started.seen.lock().unwrap().failure.is_none());
    assert!(matches!(command.action, Action::Offer { .. }) && PROTOCOL_VERSION == 1);
}

#[test]
fn a_command_the_transcript_did_not_expect_is_a_mismatch_with_both_frames() {
    let started = start("«user text 1»");
    let (mut reader, mut writer) = attach(&started);
    writer.write(&Frame::new(Body::Command(offer("«user text 2»")))).unwrap();
    assert!(reader.read().map(|frame| frame.is_none()).unwrap_or(true), "the peer stops answering");
    match started.seen.lock().unwrap().failure.clone() {
        Some(PeerError::Mismatch { expected: Some(expected), received }) => {
            assert!(expected.to_string().contains("«user text 1»") && received.to_string().contains("«user text 2»"));
        }
        other => panic!("expected a mismatch, found {other:?}"),
    }
}

#[test]
fn the_prompt_of_an_offer_only_has_to_contain_what_the_transcript_names() {
    let frame = |prompt: &str, input: &str| json!({"protocol_version": 1, "body": {"type": "command", "execution": {"conversation_id": "c"}, "action": {"type": "offer", "input_id": input, "prompt": prompt}}});
    let expected = frame("Add the CSV export", RECORDED_INPUT);
    assert!(is_expected(&mut FrameComparator::new(), &expected, &frame("Resumed. Add the CSV export, then stop.", "input-9")));
    assert!(!is_expected(&mut FrameComparator::new(), &expected, &frame("Something else", "input-9")));
}

#[test]
fn what_changes_on_every_run_does_not_make_a_command_a_mismatch() {
    let started = start("«user text 1»");
    let (mut reader, mut writer) = attach(&started);
    let command: Command = serde_json::from_value(json!({
        "fence": fence(), "execution": execution(), "command_id": "44444444-4444-4444-8444-444444444444", "deadline_ms": 99,
        "action": {"type": "offer", "input_id": INPUT, "prompt": "«user text 1»"},
    }))
    .unwrap();
    writer.write(&Frame::new(Body::Command(command))).unwrap();
    assert!(matches!(reader.read().unwrap().unwrap().body, Body::Receipt(_)));
    assert!(started.seen.lock().unwrap().failure.is_none());
}

#[test]
fn a_wait_on_the_hosts_ends_at_the_exchange_that_reaches_it_and_a_stall_ends_at_the_watchdog() {
    let activity = Activity::default();
    let reached = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ticking = {
        let (activity, reached) = (activity.clone(), reached.clone());
        std::thread::spawn(move || {
            reached.store(true, std::sync::atomic::Ordering::SeqCst);
            activity.tick();
        })
    };
    let waited = activity.wait_until(|| reached.load(std::sync::atomic::Ordering::SeqCst), std::time::Duration::from_secs(60));
    ticking.join().unwrap();
    assert!(waited);
    assert!(!activity.wait_until(|| false, std::time::Duration::from_millis(1)));
}

/// The daemon starts a host after the wait looked at the hosts, and its thread rests on that host's
/// answer: no thread works, and the host has not played.
#[test]
fn a_host_started_after_the_wait_looked_at_the_hosts_is_waited_for_too() {
    use alondra_core::clock::{self, VirtualRuntime};
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::mpsc;
    use std::time::Duration;

    let runtime = VirtualRuntime::new(1_794_733_200_000).unwrap();
    let (activity, played) = (Activity::default(), Arc::new(AtomicBool::new(true)));
    let (looked, first_look) = mpsc::channel();
    let (answer, answered) = mpsc::channel();
    let (calm, had_played) = runtime.block_on(async {
        let daemon = {
            let (activity, played) = (activity.clone(), played.clone());
            clock::spawn_thread(move || {
                first_look.recv().unwrap();
                played.store(false, SeqCst);
                activity.tick();
                let resting = clock::stream_wait();
                let _ = answered.recv();
                drop(resting);
                played.store(true, SeqCst);
                activity.tick();
            })
        };
        let ended = clock::spawn_blocking_unwatched(move || {
            let reached = || {
                let now = played.load(SeqCst);
                let _ = looked.send(());
                if !now {
                    let _ = answer.send(());
                }
                now
            };
            let calm = activity.until_calm(reached, Duration::from_secs(60), Duration::from_secs(60));
            (calm, played.load(SeqCst))
        })
        .await
        .unwrap();
        daemon.join().unwrap();
        ended
    });
    assert_eq!(calm, Calm::Reached);
    assert!(had_played, "the wait ended with a host started and not played");
}
