use super::*;

// spec: running-reason/declared-wait/working [unit]
// spec: running-reason/declared-wait/rests-on-usage-limit [unit]
// spec: running-reason/declared-wait/held-for-the-disk [unit]
// spec: running-reason/declared-wait/held-for-memory [unit]
// spec: running-reason/declared-wait/waits-for-its-turn [unit]
// spec: running-reason/declared-wait/paused-by-the-user [unit]
#[test]
fn the_line_of_a_task_in_progress_says_the_reason_it_runs_with() {
    for (reason, english, spanish) in [
        (RunningReason::Working, "Running · working", "En marcha · trabajando"),
        (RunningReason::Usage, "Queued · waits for its account's usage limit", "En cola · espera el límite de uso de su cuenta"),
        (RunningReason::Disk, "Queued · waits for room on the disk", "En cola · espera sitio en disco"),
        (RunningReason::Memory, "Queued · waits for free memory", "En cola · espera memoria libre"),
        (RunningReason::Turn, "Queued · waits for its turn", "En cola · espera su turno"),
        (RunningReason::ProviderApi, "Queued · waits for its provider's API", "En cola · espera a la API de su proveedor"),
        (RunningReason::Paused, "Queued · paused by you", "En cola · la pausaste"),
    ] {
        let state = running(reason);
        for (lang, expected) in [(Lang::En, english), (Lang::Es, spanish)] {
            let line = line(&state, Client::Tui, lang);
            assert!(line == expected || line.starts_with(&format!("{expected} · ")), "{reason:?}: {line:?}");
        }
    }
}

// spec: running-reason/declared-wait/rests-on-its-commands [unit]
#[test]
fn a_task_whose_host_rested_while_its_command_runs_is_working_and_its_line_names_the_command() {
    let state = command_runs_tests::running_a_command();
    let at = alondra_foundation::log::local_iso(command_runs_tests::STARTED_MS / 1000, 0)[11..16].to_owned();
    let test = command_runs_tests::TEST;
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        for (lang, expected) in [
            (Lang::En, format!("Running · running `{test}` · since {at}")),
            (Lang::Es, format!("En marcha · ejecutando `{test}` · desde las {at}")),
        ] {
            let (block, line) = command_line(&state, client, lang);
            assert_eq!((block.as_str(), line.as_str()), ("block:working", expected.as_str()), "{client:?} {lang:?}");
        }
    }
}

// spec: running-reason/declared-wait/runs-several-commands [unit]
#[test]
fn a_task_whose_host_rested_while_several_commands_run_says_how_many_and_the_first() {
    let mut state = command_runs_tests::running_a_command();
    let task = state.tasks.get_mut(&"t".into()).unwrap();
    let mut second = task.command_runs[0].commands[0].clone();
    second.arguments = ["bazelisk", "build", "//crates/core"].map(str::to_owned).to_vec();
    task.command_runs[0].commands.push(second);
    let at = alondra_foundation::log::local_iso(command_runs_tests::STARTED_MS / 1000, 0)[11..16].to_owned();
    let test = command_runs_tests::TEST;
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let (block, line) = command_line(&state, client, Lang::En);
        assert_eq!((block.as_str(), line.as_str()), ("block:working", format!("Running · running 2 commands · `{test}` · since {at}").as_str()), "{client:?}");
    }
}

// spec: running-reason/declared-wait/rests-on-other-tasks [unit]
#[test]
fn the_line_of_a_task_that_waits_for_another_names_it() {
    let mut state = running(RunningReason::Tasks);
    let mut awaited = state.tasks[&"t-1".into()].clone();
    awaited.id = "t-2".into();
    awaited.title = "Fix refunds".into();
    awaited.running_reason = Some(RunningReason::Working);
    state.tasks.insert(awaited.id.clone(), awaited);
    state.tasks.get_mut(&"t-1".into()).unwrap().dependencies.insert("t-2".into());
    assert_eq!(line(&state, Client::Tui, Lang::En), "Queued · waits for «Fix refunds»");
}

// spec: running-reason/declared-wait/reason-reaches-every-screen [unit]
#[test]
fn every_client_reads_the_same_reason() {
    let state = running(RunningReason::Disk);
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let line = line(&state, client, Lang::En);
        assert!(line.starts_with("Queued · waits for room on the disk"), "{client:?}: {line:?}");
    }
}
