//! The notification of the engine's over-pace card (`daemon-engine`'s `usage_pause`), as `views`
//! words it for each device's language.
// implements: usage-hold
use crate::usage_pause_fixtures::*;
use crate::usage_pause::raise_over_pace_card;
use alondra_core::now_millis;

#[test]
fn the_over_pace_card_has_the_numbers_and_two_options_and_reads_in_each_devices_language() {
    super::wired();
    use alondra_views::{Lang, push_content};
    let (domain, home) = over_pace_domain();
    raise_over_pace_card(&*domain, now_millis());
    let card = the_card(&*domain, "over-pace-").expect("a card for the day");
    assert_eq!(card.id.0, format!("over-pace-{}", alondra_daemon_engine_model::local_day(now_millis())));
    assert_eq!(card.card.kind, alondra_domain_model::CardKind::Decide);
    assert_eq!(card.author, alondra_domain_model::Author::System);
    assert!(!card.blocking);
    assert_eq!(card.card.recommended.as_deref(), Some("keep_going"));
    let alondra_domain_model::InteractionPayload::Question { options, .. } = &card.payload else { panic!("a question") };
    assert_eq!(options.iter().map(|option| option.id.as_str()).collect::<Vec<_>>(), ["pause_until_tomorrow", "keep_going"]);

    let read = domain.read();
    let english = push_content(&read, &card.id.0, Lang::En).unwrap();
    let spanish = push_content(&read, &card.id.0, Lang::Es).unwrap();
    assert_eq!(english.interruption_level, "passive");
    assert_eq!(english.alert.as_ref().unwrap().title, "Today is over its share of the weekly Claude usage");
    assert_eq!(english.alert.unwrap().body.as_deref(), Some("Personal: 41% of the week spent today, its share was 18%, 47% left"));
    assert_eq!(spanish.alert.as_ref().unwrap().title, "Hoy vas por encima de tu parte del uso semanal");
    assert_eq!(spanish.alert.unwrap().body.as_deref(), Some("Personal: hoy gastó el 41 % de la semana y su parte era el 18 %, le queda el 47 %"));
    let labels = |lang| push_content(&read, &card.id.0, lang).unwrap().actions.into_iter().map(|action| action.label).collect::<Vec<_>>();
    let english_labels = labels(Lang::En);
    let spanish_labels = labels(Lang::Es);
    assert!(english_labels.iter().any(|label| label == "Pause until tomorrow") && english_labels.iter().any(|label| label.ends_with("Keep going")), "{english_labels:?}");
    assert!(spanish_labels.iter().any(|label| label == "Pausar hasta mañana") && spanish_labels.iter().any(|label| label.ends_with("Seguir")), "{spanish_labels:?}");
    std::fs::remove_dir_all(home).unwrap();
}

/// The usage a card once averaged into «8% used today against a 7% share · 57% of the week used»:
/// one account out of its week since the day began, the other 15% into a week that just started.
#[test]
fn the_over_pace_card_quotes_each_account_and_names_the_limit_that_holds_one() {
    super::wired();
    use alondra_core::accounts::{AccountId, AccountState, AccountStatus, Provider};
    use alondra_core::usage::{Share, UsageReading, WindowKind, WindowReading};
    use alondra_views::{Lang, push_content};
    let (domain, home) = domain();
    let account = |id: AccountId, name: &str| AccountStatus { antigravity: None, provider: Provider::Claude, id, name: name.into(),
        state: AccountState::SignedIn, native_identity: None, email: None, plan: None, billing: Default::default(), sign_ins: 0, profile: None };
    let second = AccountId::parse("claude-2").unwrap();
    let state = domain.state();
    domain.execute_as_system(alondra_domain_model::CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "two-claude-accounts".into(),
        expected_revision: state.revision, command: alondra_domain_model::Command::RecordAccounts {
            accounts: vec![account(AccountId::default_account(), "Default"), account(second.clone(), "Claude 2")],
            reserve: alondra_core::usage::default_reserve(),
        },
    }).unwrap();
    let now = now_millis();
    let window = |kind, used, resets_at| WindowReading { kind, used: Share::of(used), resets_at, exhausted: false, models: vec![] };
    let read = |id: &AccountId, session: WindowReading, week: WindowReading| {
        crate::usage_probe::record(&*domain, id, UsageReading { windows: vec![session, week], plan: Some("max".into()), complete: true }, now_millis());
    };
    read(&AccountId::default_account(), window(WindowKind::Session, 0.0, None), window(WindowKind::Weekly, 1.0, Some(now + 5 * 3_600_000)));
    for (session, week) in [(0.0, 0.0), (0.69, 0.15)] {
        read(&second, window(WindowKind::Session, session, Some(now + 3_600_000)), window(WindowKind::Weekly, week, Some(now + 6 * 86_400_000 + 17 * 3_600_000)));
    }
    raise_over_pace_card(&*domain, now_millis());
    let card = the_card(&*domain, "over-pace-").expect("no account that can work has any of today's share left");
    let read = domain.read();
    let body = |lang| push_content(&read, &card.id.0, lang).unwrap().alert.unwrap().body.unwrap();
    let english = body(Lang::En);
    assert!(english.starts_with("Claude 2: 15% of the week spent today, its share was 14%, 85% left · Default: at its weekly limit, back "), "{english}");
    let spanish = body(Lang::Es);
    assert!(spanish.starts_with("Claude 2: hoy gastó el 15 % de la semana y su parte era el 14 %, le queda el 85 % · Default: en su límite semanal, vuelve el "), "{spanish}");
    std::fs::remove_dir_all(home).unwrap();
}
