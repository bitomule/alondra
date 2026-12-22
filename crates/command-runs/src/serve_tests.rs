use super::*;
use crate::runner::tests::helper;
use crate::runs::tests::{fixture, state_with};
use alondra_domain_model::command_runs::CommandEnd;
use std::time::Duration;

// spec: command-runs/run-and-wake/time-limit [unit]
#[tokio::test(start_paused = true)]
async fn the_commands_wake_at_the_time_limit_of_a_command_and_stop_it_with_nothing_else_happening() {
    let dir = fixture();
    let state = Arc::new(state_with(&dir, &[helper("waits_until_it_is_stopped")], None));
    let (_changes, unchanged) = tokio::sync::watch::channel(0_u64);
    let (sender, mut recorded) = tokio::sync::mpsc::unbounded_channel();
    let started = clock::instant();
    let serving = tokio::spawn(serve(unchanged, None, Arc::new(runs::Open), Arc::new(move || state.clone()), Arc::new(move |command| {
        let _ = sender.send(command);
    })));

    let mut seen = Vec::new();
    while let Some(command) = recorded.recv().await {
        let timed_out = matches!(&command, Command::RecordCommandEnded { end: CommandEnd::TimedOut { .. }, .. });
        seen.push(command);
        if timed_out {
            break;
        }
    }
    serving.abort();

    assert!(matches!(&seen[..], [Command::RecordCommandStarted { .. }, Command::RecordCommandEnded { end: CommandEnd::TimedOut { .. }, .. }]), "{seen:?}");
    assert!(clock::since(started) >= Duration::from_secs(120 * 60), "stopped at its time limit of 120 minutes, not before");
}
