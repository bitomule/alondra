// implements: fake-hosts/contract
// implements: session-recovery
//! The host contract: the journaled events a host sends, in order, from the moment a client
//! attaches. The real host and its fake each run the same case and must send what the contract
//! pins here, so a change to one the other does not copy fails the test of the one that drifted.
//! Two sequences are the same when they hold the same events in the same order with the same type
//! and state fields; ids, times and text bodies are not compared, cursors are.
use alondra_agent_protocol::Observation;
use serde_json::Value;

/// What a host sent from its attach: the capability it announced and each journaled event as
/// `cursor shape`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub announces_host_state: bool,
    pub events: Vec<String>,
}

/// An event as the contract compares it: its cursor, its type and the fields that decide what a
/// client does with it.
pub fn shape(cursor: u64, observation: &Observation) -> String {
    let body = match observation {
        Observation::HostState { turn_open, native, outstanding_inputs, offered_inputs, open_decisions, idle } => format!(
            "host_state turn_open={turn_open} native={} outstanding={} offered={} decisions={} idle={idle}",
            serde_json::to_value(native).ok().and_then(|native| native.as_str().map(str::to_owned)).unwrap_or_default(),
            outstanding_inputs.len(),
            offered_inputs.len(),
            open_decisions.len(),
        ),
        Observation::Sdk { payload, .. } => {
            let field = |name: &str| payload.get(name).and_then(Value::as_str).unwrap_or("-");
            let detail = match field("type") {
                "command_lifecycle" => field("state"),
                "system" | "result" => field("subtype"),
                _ => "-",
            };
            let named = if field("type") == "-" { field("method") } else { field("type") };
            format!("sdk {named} {detail}")
        }
        Observation::DecisionRequested { .. } => "decision_requested".to_owned(),
        Observation::DecisionSettled { .. } => "decision_settled".to_owned(),
        Observation::ProcessExited { exit_code, signal } => format!("process_exited {exit_code:?} {signal:?}"),
    };
    format!("{cursor} {body}")
}

/// Reads a host's events until its native process exits, with `next` giving each as it is journaled.
pub fn record(announces_host_state: bool, mut next: impl FnMut() -> (u64, Observation)) -> Recorded {
    let mut events = Vec::new();
    loop {
        let (cursor, observation) = next();
        events.push(shape(cursor, &observation));
        assert!(events.len() < 64, "the host never ended: {events:#?}");
        if matches!(observation, Observation::ProcessExited { .. }) {
            return Recorded { announces_host_state, events };
        }
    }
}

/// Whether `real` and `fake` are the same sequence; when not, the first position where they differ,
/// from 1, with what each held there.
pub fn compare(real: &[String], fake: &[String]) -> Result<(), String> {
    for position in 0..real.len().max(fake.len()) {
        let (real_event, fake_event) = (real.get(position), fake.get(position));
        if real_event != fake_event {
            let held = |event: Option<&String>| event.map_or("no event".to_owned(), |event| format!("{event:?}"));
            return Err(format!("the sequences differ at position {}: the real host sent {}, the fake sent {}", position + 1, held(real_event), held(fake_event)));
        }
    }
    Ok(())
}

/// The sequence a host must send, as lines of `cursor shape`.
pub fn pinned(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| (*line).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sequence(extra_state_at_3: bool) -> Vec<String> {
        let state = |cursor: u64, running: &str| format!("{cursor} host_state turn_open=true native={running} outstanding=1 offered=1 decisions=0 idle=false");
        let mut events = vec![
            "1 host_state turn_open=false native=unstarted outstanding=0 offered=0 decisions=0 idle=false".to_owned(),
            state(2, "unstarted"),
        ];
        if extra_state_at_3 {
            events.push(state(3, "running"));
        }
        events.push(format!("{} sdk result success", events.len() + 1));
        events
    }

    // spec: fake-hosts/contract/a-fake-that-drifts-from-its-real-host-fails-the-contract [unit]
    #[test]
    fn a_host_that_sends_one_more_host_state_fails_naming_the_first_position_that_differs() {
        let (real, fake) = (sequence(true), sequence(false));

        let failure = compare(&real, &fake).unwrap_err();

        assert_eq!(
            failure,
            format!("the sequences differ at position 3: the real host sent {:?}, the fake sent {:?}", real[2], fake[2])
        );
        assert_eq!(compare(&real, &real), Ok(()));
    }
}
