// implements: session-recovery
//! The host contract on the Claude host: `sdk_worker_test` runs it on the real Node host with the
//! scripted native Claude and `claude_host_model_test` on both fakes (the orchestrator's batch host and the
//! daemon's task host), and both must send the sequence
//! the contract pins. The host is read below the batch: every journaled event, `host_state` included.
use super::orchestrator::Batches;

#[path = "../../../provider-host/host_contract/contract.rs"]
pub(super) mod contract;

/// A Claude host's whole run of one turn: the cursor of each event and its shape.
fn turn() -> contract::Recorded {
    let mut batches = Batches::new();
    let mut host = batches.start(SESSION, false, "Plan the pending requests");
    let announces = host.announces_host_state();
    let recorded = contract::record(announces, || {
        let journaled = host.next_journaled().unwrap();
        (journaled.cursor, journaled.observation)
    });
    host.stop().unwrap();
    recorded
}

const SESSION: &str = "00000000-0000-4000-8000-00000000c0de";

/// Every event a Claude host journals while a turn is offered and answered with one text message.
fn pinned_turn() -> Vec<String> {
    contract::pinned(&[
        "1 host_state turn_open=false native=unstarted outstanding=0 offered=0 decisions=0 idle=false",
        "2 host_state turn_open=false native=running outstanding=0 offered=0 decisions=0 idle=false",
        "3 host_state turn_open=true native=running outstanding=1 offered=1 decisions=0 idle=false",
        "4 sdk command_lifecycle queued",
        "5 sdk command_lifecycle started",
        "6 sdk system init",
        "7 sdk assistant -",
        "8 host_state turn_open=true native=running outstanding=0 offered=1 decisions=0 idle=false",
        "9 sdk result success",
        "10 host_state turn_open=false native=running outstanding=0 offered=1 decisions=0 idle=false",
        "11 sdk command_lifecycle completed",
        "12 process_exited Some(0) None",
    ])
}

// spec: fake-hosts/contract/a-host-that-reports-its-state-does-it-from-the-attach [unit]
#[test]
fn a_claude_host_announces_host_state_and_journals_it_first_at_cursor_one() {
    let recorded = turn();

    assert!(recorded.announces_host_state, "the host announced no host_state capability");
    assert_eq!(recorded.events[0], "1 host_state turn_open=false native=unstarted outstanding=0 offered=0 decisions=0 idle=false");
}

// spec: fake-hosts/contract/a-whole-turn-on-the-claude-host [unit]
#[test]
fn a_claude_host_journals_the_same_events_over_a_whole_turn_as_the_contract_pins() {
    let recorded = turn();

    assert_eq!(contract::compare(&pinned_turn(), &recorded.events), Ok(()));
}

/// Every event a Claude host journals while the daemon offers it a prompt the native Claude has no
/// script for and it answers with a result, as far as the result.
fn pinned_launch() -> Vec<String> {
    contract::pinned(&[
        "1 host_state turn_open=false native=unstarted outstanding=0 offered=0 decisions=0 idle=false",
        "2 host_state turn_open=false native=running outstanding=0 offered=0 decisions=0 idle=false",
        "3 host_state turn_open=true native=running outstanding=1 offered=1 decisions=0 idle=false",
        "4 sdk command_lifecycle queued",
        "5 sdk command_lifecycle started",
        "6 sdk system session_title_changed",
        "7 sdk system init",
        "8 sdk system dev_intent",
        "9 sdk system future_subtype",
        "10 sdk result success",
    ])
}

// spec: fake-hosts/contract/a-whole-turn-on-the-claude-host [unit]
#[test]
fn a_claude_host_a_daemon_launches_journals_the_same_events_up_to_the_result_as_the_contract_pins() {
    let launched = super::launch("Write the release notes", None);

    assert_eq!(contract::compare(&pinned_launch(), &launched.journaled), Ok(()));
}

/// Every event a Claude host journals while the daemon offers it a prompt the native Claude answers
/// with one text message and a result, to the `host_state` that closes the turn.
fn pinned_launched_turn() -> Vec<String> {
    contract::pinned(&[
        "1 host_state turn_open=false native=unstarted outstanding=0 offered=0 decisions=0 idle=false",
        "2 host_state turn_open=false native=running outstanding=0 offered=0 decisions=0 idle=false",
        "3 host_state turn_open=true native=running outstanding=1 offered=1 decisions=0 idle=false",
        "4 sdk command_lifecycle queued",
        "5 sdk command_lifecycle started",
        "6 sdk system session_title_changed",
        "7 sdk system init",
        "8 sdk system dev_intent",
        "9 sdk system future_subtype",
        "10 sdk assistant -",
        "11 host_state turn_open=true native=running outstanding=0 offered=1 decisions=0 idle=false",
        "12 sdk result success",
        "13 host_state turn_open=false native=running outstanding=0 offered=1 decisions=0 idle=false",
    ])
}

// spec: fake-hosts/contract/a-whole-turn-on-the-claude-host [unit]
#[test]
fn a_claude_host_a_daemon_launches_journals_a_one_message_turn_to_its_closing_host_state_as_the_contract_pins() {
    let launched = super::launch("large-context-unsized", None);

    let pinned = pinned_launched_turn();
    assert_eq!(contract::compare(&pinned, &launched.whole_journal[..pinned.len().min(launched.whole_journal.len())]), Ok(()));
}
