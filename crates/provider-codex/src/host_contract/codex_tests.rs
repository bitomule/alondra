// implements: session-recovery
//! The host contract on the Codex host: `codex_host_test` runs it on the real Codex host with the
//! fake app-server and `provider_codex_test` on the fake, and both must send the sequence the
//! contract pins. The host is read below the batch: every journaled event, `host_state` included.
use super::*;

#[path = "../../../provider-host/host_contract/contract.rs"]
mod contract;

/// A Codex host's whole run of one turn: the cursor of each event and its shape.
fn turn() -> contract::Recorded {
    let clock = held_clock();
    let _held = clock.enter();
    let setup = setup("complete");
    let mut host = Running(Some(setup.start().unwrap_or_else(|error| panic!("the batch did not start: {error:?} ({:?})", (setup.under.trouble)()))));
    let announces = host.announces_host_state();
    let recorded = contract::record(announces, || {
        let journaled = host.next_journaled().unwrap();
        (journaled.cursor, journaled.observation)
    });
    host.stop().unwrap();
    recorded
}

/// Every event a Codex host journals while a turn is offered and answered with one text message.
fn pinned_turn() -> Vec<String> {
    contract::pinned(&[
        "1 host_state turn_open=false native=unstarted outstanding=0 offered=0 decisions=0 idle=false",
        "2 host_state turn_open=false native=running outstanding=1 offered=1 decisions=0 idle=false",
        "3 sdk alondra/orchestratorPolicy -",
        "4 sdk alondra/threadReady -",
        "5 sdk alondra/inputStarting -",
        "6 sdk alondra/inputAccepted -",
        "7 host_state turn_open=true native=running outstanding=0 offered=1 decisions=0 idle=false",
        "8 sdk turn/started -",
        "9 sdk item/started -",
        "10 sdk item/agentMessage/delta -",
        "11 sdk item/completed -",
        "12 sdk turn/completed -",
        "13 host_state turn_open=false native=running outstanding=0 offered=1 decisions=0 idle=true",
        "14 process_exited None Some(\"SIGTERM\")",
    ])
}

// spec: fake-hosts/contract/a-host-that-reports-its-state-does-it-from-the-attach [unit]
#[test]
fn a_codex_host_announces_host_state_and_journals_it_first_at_cursor_one() {
    let recorded = turn();

    assert!(recorded.announces_host_state, "the host announced no host_state capability");
    assert_eq!(recorded.events[0], "1 host_state turn_open=false native=unstarted outstanding=0 offered=0 decisions=0 idle=false");
}

// spec: fake-hosts/contract/a-whole-turn-on-the-codex-host [unit]
#[test]
fn a_codex_host_journals_the_same_events_over_a_whole_turn_as_the_contract_pins() {
    let recorded = turn();

    assert_eq!(contract::compare(&pinned_turn(), &recorded.events), Ok(()));
}
