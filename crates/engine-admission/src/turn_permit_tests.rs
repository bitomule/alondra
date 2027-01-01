// spec: turn-permit
use super::command_slot_tests::*;
use super::tests::{run, start, world};
use alondra_domain_model::TaskPriority;
use super::*;
use crate::domain_runtime::DomainRuntime;
use alondra_domain_model::{Actor, Command};

fn resting_with_a_message() -> (super::tests::Home, Arc<DomainRuntime>) {
    let (home, domain) = world();
    create(&domain, "t-a", TaskPriority::Normal);
    start(&domain, "t-a", BASE);
    end_turn(&domain, "t-a");
    run(&domain, Actor::System, Command::TellNode { task_id: "t-a".into(), text: "Run the suites again".into(), from_user: true, answers: None });
    (home, domain)
}

fn permit(domain: &DomainRuntime) -> bool {
    domain.admission().gave_slot(&"t-a".into())
}

// spec: turn-permit/TurnPermit/carrier-takes-it
// spec: turn-permit/TurnPermit/carrier-ends
#[test]
fn a_carrier_that_ends_gives_the_turn_back_and_the_gate_gives_it_again() {
    let (_home, domain) = resting_with_a_message();
    look(&domain, BASE);
    assert!(permit(&domain));
    domain.admission().owner_ended(&"t-a".into(), &|| {});
    assert!(!permit(&domain), "its turn waits again");
    assert!(domain.state().unwrap().waits_for_turn(&"t-a".into()));
    look(&domain, BASE);
    assert!(permit(&domain), "a new takeover carries it");
}

// spec: turn-permit/TurnPermit/node-reads-it
// spec: turn-permit/TurnPermit/turn-is-withdrawn
#[test]
fn a_permit_ends_once_the_node_reads_the_input_or_the_turn_is_no_longer_asked_for() {
    for read in [true, false] {
        let (_home, domain) = resting_with_a_message();
        look(&domain, BASE);
        assert!(permit(&domain));
        if read {
            turn_starts(&domain, "t-a", BASE);
        } else {
            run(&domain, Actor::User { user_id: "u".into() }, Command::CancelTask { task_id: "t-a".into(), reason: None });
        }
        look(&domain, BASE);
        assert!(!permit(&domain), "read: {read}");
    }
}

// spec: turn-permit/TurnPermit/turn-is-withdrawn
#[test]
fn a_turn_withdrawn_while_it_waits_never_gets_a_permit() {
    let (_home, domain) = resting_with_a_message();
    assert!(domain.state().unwrap().waits_for_turn(&"t-a".into()) && !permit(&domain), "its turn waits without a permit");
    run(&domain, Actor::User { user_id: "u".into() }, Command::CancelTask { task_id: "t-a".into(), reason: None });
    look(&domain, BASE);
    assert!(!permit(&domain));
}
