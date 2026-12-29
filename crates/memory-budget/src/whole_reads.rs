use crate::allocation::peak_of;
use crate::home::{Home, REALISTIC, Shape};
use crate::runtime::{open, run};
use alondra_domain_model::{Actor, Command, TaskId};

const OPENING_CEILING: i64 = 96 * 1024 * 1024;

fn peak_of_opening(home: &Home) -> i64 {
    let (runtime, peak) = peak_of(|| open(home));
    drop(runtime);
    peak
}

// spec: daemon-memory/whole-reads/twenty-commands-after-notes-take-at-most-8-mb-at-once [unit]
#[test]
fn a_command_after_a_noted_edit_never_holds_a_second_copy_of_the_domain() {
    let home = Home::realistic();
    let runtime = open(&home);
    let tell = |n: usize| {
        runtime.store.lock().unwrap().save_edit_notice_checkout("session-1", "/tmp/checkout", &format!("look {n}"), n as i64).unwrap();
        let task = TaskId::from(format!("running-{n}").as_str());
        run(&runtime, &Actor::System, &format!("tell-{n}"), Command::TellNode { task_id: task, text: "Go on".into(), from_user: true, answers: None }).unwrap();
    };
    tell(0);

    let ((), peak) = peak_of(|| (1..=20).for_each(tell));

    assert!(peak <= 8 * 1024 * 1024, "20 commands, each after a noted edit, held up to {peak} bytes more than before them");
}

// spec: daemon-memory/whole-reads/opening-the-domain-leaves-the-details-of-ended-tasks-on-disk [unit]
#[test]
fn opening_the_domain_never_holds_the_details_of_ended_tasks() {
    let cut = Home::built(&Shape { validations: 0, specs: 0, stages: 0, ..REALISTIC });

    let (realistic, cut) = (peak_of_opening(&Home::realistic()), peak_of_opening(&cut));

    assert!(realistic <= cut + 4 * 1024 * 1024, "opening held up to {realistic} bytes, and {cut} without the validations, specs and stages of ended tasks");
}

// spec: daemon-memory/whole-reads/opening-the-realistic-home-takes-at-most-96-mb-at-once [unit]
#[test]
fn opening_the_realistic_home_peaks_under_its_ceiling() {
    let peak = peak_of_opening(&Home::realistic());

    assert!(peak <= OPENING_CEILING, "opening the realistic HOME held up to {peak} bytes at once, over the {OPENING_CEILING} of the ceiling");
}
