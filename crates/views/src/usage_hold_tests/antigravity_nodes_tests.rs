use super::*;

// spec: antigravity-nodes/nodes/blocked-tools-hold-the-task-and-the-account [unit]
// spec: antigravity-nodes/nodes/blocked-tools-card-options [unit]
#[test]
fn the_card_of_an_account_without_alondras_tools_says_it_and_offers_to_try_again_or_move_in_each_language() {
    use alondra_core::antigravity_account::{Access, Settings};
    let mut state = sdk_task();
    let google = |id: &str, name: &str| AccountStatus { antigravity: Some(alondra_core::accounts::AntigravityStatus::of(&Settings::of(Access::Google), false)), ..account(Provider::Antigravity, id, name) };
    let generation = state.lifecycle_of(&"t-1".into()).unwrap().generation();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.provider = Provider::Antigravity;
    task.account = Some(AccountId::default_account());
    task.final_presentation = None;
    state.accounts = vec![google("default", "Work"), google("home", "Home")];
    state.await_tools(&"t-1".into(), generation);
    state.revision = state.revision.max(state.tasks[&"t-1".into()].revision);
    let turn = state.lifecycle_of(&"t-1".into()).unwrap().turn().expect("its turn runs").to_owned();
    execute(&mut state, alondra_domain_model::Actor::System, alondra_domain_model::Command::RecordTurnBoundary { task_id: "t-1".into(), generation, turn: turn.as_str().to_owned(), failure: None, failed: None });
    let id = state.interactions.values().find(|card| card.system_card == Some(alondra_domain_model::SystemCard::ToolsBlocked)).expect("the task stops on its card").id.clone();
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let read = |lang| {
            let view = render(&state, &LiveSnapshot::default(), client, lang, &format!("card:{id}"), "");
            let card = card_of(&view);
            let labels: Vec<String> = card.actions.iter().chain(&card.more).map(|action| action.label.trim_start_matches("★ ").to_owned()).collect();
            (card.title.clone(), card.why.clone().unwrap_or_default(), labels)
        };
        let (title, why, labels) = read(Lang::Es);
        assert_eq!(title, "Esta cuenta de Antigravity no deja a los nodos usar las herramientas de Alondra", "{client:?}");
        assert!(why.contains("«Work»"), "{client:?}: {why}");
        assert_eq!(labels[..2], ["Reintentar", "Pasar a «Home»"], "{client:?}");
        let (title, why, labels) = read(Lang::En);
        assert_eq!(title, "This Antigravity account does not let nodes use Alondra's tools", "{client:?}");
        assert!(why.contains("“Work”"), "{client:?}: {why}");
        assert_eq!(labels[..2], ["Try again", "Move to “Home”"], "{client:?}");
    }
    for (lang, said) in [(Lang::En, "Does not let nodes use Alondra's tools"), (Lang::Es, "No deja a los nodos usar las herramientas de Alondra")] {
        let shown = serde_json::to_string(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "accounts", "")).unwrap();
        assert!(shown.contains(said), "{shown}");
    }
}
