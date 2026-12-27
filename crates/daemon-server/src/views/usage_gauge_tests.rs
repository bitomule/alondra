use super::*;

pub(in crate::views) const NOW: Millis = 1_790_192_202_000;
const HOUR: Millis = 3_600_000;

pub(in crate::views) fn line(name: &str, stand: AccountStand, week: Option<f64>, five: Option<f64>, today: Option<(f64, f64)>) -> AccountLine {
    let mut line = AccountLine { name: name.into(), stand, margin: week.map(|week| 1.0 - week / 100.0), week_percent: week,
        five_hour_percent: five, today_spent: today.map(|(spent, _)| spent), today_share: today.map(|(_, share)| share),
        week_resets_at: Some(NOW + 4 * 24 * HOUR), five_hour_resets_at: Some(NOW + 2 * HOUR), measured_at: Some(NOW), state: None, limit: None, sign_in: None };
    line.state = usage::usage_state(&line, usage::default_reserve());
    line
}

pub(in crate::views) fn provider(provider: Provider, accounts: Vec<AccountLine>) -> ProviderUsage {
    ProviderUsage { provider, accounts }
}

fn usage_of(providers: &[ProviderUsage], lang: Lang) -> Gauge {
    usage_gauge(providers, lang, NOW).unwrap()
}

fn room() -> Vec<ProviderUsage> {
    vec![
        provider(Provider::Claude, vec![line("Principal", AccountStand::CanWork, Some(30.0), Some(10.0), Some((2.0, 15.0))),
            line("Facturas", AccountStand::PayPerUse, None, None, None)]),
        provider(Provider::Codex, vec![line("Codex", AccountStand::CanWork, Some(20.0), Some(5.0), None)]),
    ]
}

#[test]
fn one_usage_gauge_replaces_the_claude_ones_and_lists_every_account_by_provider() {
    let usage = usage_of(&room(), Lang::En);
    assert_eq!((usage.label.as_str(), usage.text.as_str(), usage.level), ("Usage", "with room", Level::Calm));
    assert_eq!(usage.detail.as_deref(), Some("You can go on: Claude and Codex have room"));
    let parts: Vec<_> = usage.parts.iter().map(|part| (part.group.as_deref().unwrap(), part.label.as_str(), part.text.as_str(), part.level)).collect();
    assert_eq!(parts, [("Claude", "Principal", "with room", Level::Calm), ("Claude", "Facturas", "per use", Level::Calm),
        ("Codex", "Codex", "with room", Level::Calm)]);
    assert!(usage.parts[0].lines[0].starts_with("70% of the week left · resets "), "{:?}", usage.parts[0].lines);
    assert_eq!(usage.parts[0].lines.len(), 1, "within today's share and a free window there is nothing else to say");
    assert_eq!(usage.parts[0].detail.as_deref(), Some(usage.parts[0].lines[0].as_str()), "older clients read the same sentences");
    assert!(!usage.parts[0].lines[0].contains("2026-"), "reset dates are human, not ISO");
    let spanish = usage_of(&room(), Lang::Es);
    assert_eq!((spanish.label.as_str(), spanish.text.as_str()), ("Uso", "con margen"));
    assert_eq!(spanish.detail.as_deref(), Some("Puedes seguir: Claude y Codex tienen margen"));
    assert!(spanish.parts[0].lines[0].starts_with("Le queda el 70 % de la semana · se reinicia "));
    assert_eq!(spanish.parts[1].lines, ["De pago por uso: solo la usan las peticiones que la eligen"]);
}

#[test]
fn the_gauge_names_the_provider_in_the_worst_state() {
    let mut over = room();
    over[0].accounts[0] = line("Principal", AccountStand::CanWork, Some(30.0), Some(10.0), Some((18.0, 15.0)));
    let usage = usage_of(&over, Lang::Es);
    assert_eq!((usage.label.as_str(), usage.text.as_str(), usage.level), ("Claude", "por encima del ritmo", Level::Warm));
    assert_eq!(usage.detail.as_deref(), Some("Claude va por encima del ritmo de hoy: seguir gasta parte de los próximos días"));
    assert_eq!(usage.parts[0].lines[1], "Hoy: 18 % gastado, tocaba 15 %");

    let mut low = room();
    low[1].accounts[0] = line("Codex", AccountStand::CanWork, Some(20.0), Some(95.0), None);
    let usage = usage_of(&low, Lang::En);
    assert_eq!((usage.label.as_str(), usage.text.as_str(), usage.level), ("Codex", "running low", Level::Warm));
    assert!(usage.parts[2].lines[1].starts_with("The 5-hour window is nearly full · frees up in 2 h"), "{:?}", usage.parts[2].lines);
    let mut week = room();
    week[1].accounts[0] = line("Codex", AccountStand::CanWork, Some(90.0), Some(5.0), None);
    assert_eq!(usage_of(&week, Lang::Es).parts[2].lines.len(), 1, "a week running low says so in its own line, without the window");
    assert!(usage_of(&week, Lang::Es).parts[2].lines[0].starts_with("Le queda el 10 % de la semana"));

    let mut both = over.clone();
    both[1] = low[1].clone();
    assert_eq!(usage_of(&both, Lang::En).text, "running low", "running low is worse than over pace");
}

#[test]
fn a_provider_has_room_while_its_best_account_does() {
    let mut one_out = room();
    one_out[0].accounts.insert(0, line("Trabajo", AccountStand::AtLimit { until: Some(NOW + HOUR) }, None, None, None));
    let usage = usage_of(&one_out, Lang::En);
    assert_eq!((usage.text.as_str(), usage.level), ("Trabajo has no room", Level::Warm));
    assert_eq!((usage.parts[0].text.as_str(), usage.parts[0].level), ("no room", Level::Hot));
    assert!(usage.parts[0].lines[0].starts_with("At its limit · back in 1 h ("), "{:?}", usage.parts[0].lines);
}

#[test]
fn with_no_account_able_to_work_the_gauge_is_red_says_when_it_comes_back_and_who_goes_on() {
    let mut out = room();
    out[0].accounts = vec![line("Principal", AccountStand::AtLimit { until: Some(NOW + 2 * HOUR) }, None, None, None),
        line("Trabajo", AccountStand::SignedOut, None, None, None)];
    out[0].accounts[1].sign_in = Some("CLAUDE_CONFIG_DIR=~/.alondra/accounts/trabajo claude".into());
    let usage = usage_of(&out, Lang::Es);
    assert_eq!((usage.label.as_str(), usage.level), ("Claude", Level::Hot));
    assert!(usage.text.starts_with("sin margen · vuelve "), "{}", usage.text);
    let detail = usage.detail.unwrap();
    assert!(detail.starts_with("Claude no tiene margen: sus tareas nuevas esperan · vuelve en 2 h (") && detail.ends_with(") · Codex sigue"), "{detail}");
    assert_eq!(usage.parts[1].lines, ["Sin sesión. Abre Terminal en el Mac, ejecuta CLAUDE_CONFIG_DIR=~/.alondra/accounts/trabajo claude e inicia sesión con /login"]);
    let alone = usage_of(&out[..1], Lang::En);
    assert!(!alone.detail.unwrap().contains("goes on"), "no one else to go on");
    let signed_out = [provider(Provider::Claude, vec![line("Trabajo", AccountStand::SignedOut, None, None, None)])];
    let usage = usage_of(&signed_out, Lang::En);
    assert_eq!((usage.text.as_str(), usage.detail.as_deref()), ("signed out", Some("Claude is signed out: its new tasks wait")));
}

#[test]
fn a_single_provider_is_always_named() {
    let usage = usage_of(&room()[..1], Lang::Es);
    assert_eq!((usage.label.as_str(), usage.text.as_str()), ("Claude", "con margen"));
    assert_eq!(usage.detail.as_deref(), Some("Puedes seguir: Claude tiene margen"));
}

#[test]
fn an_account_not_checked_yet_says_so_and_shows_no_gauge_alone() {
    let mut unchecked = line("Default", AccountStand::CanWork, None, None, None);
    unchecked.state = None;
    unchecked.measured_at = None;
    assert!(usage_gauge(&[provider(Provider::Claude, vec![unchecked.clone()])], Lang::Es, NOW).is_none());
    let mut both = room();
    both[0].accounts.push(unchecked);
    let part = usage_of(&both, Lang::Es).parts.into_iter().find(|part| part.label == "Default").unwrap();
    assert_eq!((part.text.as_str(), part.lines.as_slice()), ("sin comprobar", ["Alondra aún no ha comprobado esta cuenta".to_owned()].as_slice()));
}

#[test]
fn nothing_to_show_without_a_subscription_account() {
    let per_use = [provider(Provider::Claude, vec![line("Facturas", AccountStand::PayPerUse, None, None, None)])];
    assert!(usage_gauge(&per_use, Lang::En, NOW).is_none());
}

#[test]
fn an_account_not_measured_or_measured_long_ago_says_so() {
    let mut never = line("Principal", AccountStand::CanWork, None, None, None);
    never.measured_at = None;
    let usage = usage_of(&[provider(Provider::Claude, vec![never])], Lang::Es);
    assert_eq!((usage.text.as_str(), usage.parts[0].lines.len()), ("sin medir", 0));
    let mut old = line("Principal", AccountStand::CanWork, Some(30.0), None, None);
    old.measured_at = Some(NOW - 2 * HOUR);
    let english = usage_of(&[provider(Provider::Claude, vec![old.clone()])], Lang::En);
    assert_eq!(english.parts[0].lines.last().map(String::as_str), Some("Measured 2 h ago"));
    let spanish = usage_of(&[provider(Provider::Claude, vec![old])], Lang::Es);
    assert_eq!(spanish.parts[0].lines.last().map(String::as_str), Some("Medido hace 2 h"));
}

fn claude(accounts: Vec<AccountLine>) -> ProviderUsage {
    provider(Provider::Claude, accounts)
}

fn working(name: &str) -> AccountLine {
    line(name, AccountStand::CanWork, Some(30.0), Some(10.0), Some((2.0, 15.0)))
}

fn at_its_limit(name: &str, limit: Option<PlanLimit>) -> AccountLine {
    let mut line = line(name, AccountStand::AtLimit { until: Some(NOW + 2 * HOUR) }, Some(100.0), None, None);
    line.limit = limit;
    line
}

fn signed_out(name: &str) -> AccountLine {
    let mut line = line(name, AccountStand::SignedOut, None, None, None);
    line.measured_at = None;
    line
}

fn never_measured_line(name: &str) -> AccountLine {
    let mut line = line(name, AccountStand::CanWork, None, None, None);
    line.measured_at = None;
    line
}

fn stateless(name: &str, stand: AccountStand) -> AccountLine {
    let mut line = line(name, stand, Some(30.0), None, None);
    line.state = None;
    line
}

fn header(providers: &[ProviderUsage], lang: Lang) -> (String, String, Level, bool) {
    let usage = usage_of(providers, lang);
    (usage.label, usage.text, usage.level, usage.neutral)
}

fn said(label: &str, text: &str, level: Level) -> (String, String, Level, bool) {
    (label.into(), text.into(), level, false)
}

// spec: account-usage/header/stopped-account-is-named [unit]
#[test]
fn the_header_names_an_account_at_its_limit_while_another_can_work() {
    let over = line("Claude 2", AccountStand::CanWork, Some(50.0), Some(10.0), Some((15.0, 14.0)));
    let providers = [claude(vec![at_its_limit("Default", Some(PlanLimit::Week)), over])];
    assert_eq!(header(&providers, Lang::Es), said("Claude", "Default sin margen", Level::Warm));
    assert_eq!(header(&providers, Lang::En), said("Claude", "Default has no room", Level::Warm));
}

// spec: account-usage/header/signed-out-account-is-named [unit]
#[test]
fn the_header_names_a_signed_out_account_while_another_can_work() {
    let providers = [claude(vec![signed_out("Default"), working("Claude 2")])];
    assert_eq!(header(&providers, Lang::Es), said("Claude", "Default sin sesión", Level::Warm));
    assert_eq!(header(&providers, Lang::En), said("Claude", "Default is signed out", Level::Warm));
}

// spec: account-usage/header/several-stopped-are-counted [unit]
#[test]
fn with_several_stopped_accounts_the_header_names_the_first_and_counts_the_rest() {
    let providers = [claude(vec![at_its_limit("Default", None), signed_out("Trabajo"), working("Claude 2")])];
    assert_eq!(header(&providers, Lang::Es).1, "Default sin margen y 1 más");
    assert_eq!(header(&providers, Lang::En).1, "Default has no room, and 1 more");
}

// spec: account-usage/header/detail-says-which-limit [unit]
#[test]
fn the_line_under_the_header_says_why_the_account_stopped_and_that_work_goes_on() {
    let detail = |first: AccountLine, lang| usage_of(&[claude(vec![first, working("Claude 2")])], lang).detail.unwrap();
    let weekly = || at_its_limit("Default", Some(PlanLimit::Week));
    assert_eq!(detail(weekly(), Lang::Es), "Default en su límite semanal · el trabajo nuevo sigue en las demás cuentas de Claude");
    assert_eq!(detail(weekly(), Lang::En), "Default is at its weekly limit · new work goes on in Claude's other accounts");
}

// spec: account-usage/header/signed-out-detail-asks-to-sign-in [unit]
#[test]
fn the_line_under_the_header_asks_to_sign_in_to_a_signed_out_account_whose_work_waits() {
    let detail = |lang| usage_of(&[claude(vec![signed_out("Default"), working("Claude 2")])], lang).detail.unwrap();
    assert_eq!(detail(Lang::Es), "Default sin sesión · inicia sesión: el trabajo que le toca espera");
    assert_eq!(detail(Lang::En), "Default is signed out · sign in: the work that falls on it waits");
}

// spec: account-usage/header/waiting-provider-is-red [unit]
#[test]
fn a_provider_with_no_account_able_to_work_is_red() {
    let providers = [claude(vec![at_its_limit("Default", None), signed_out("Trabajo")])];
    let (label, text, level, _) = header(&providers, Lang::Es);
    assert_eq!((label.as_str(), level), ("Claude", Level::Hot));
    assert!(text.starts_with("sin margen · vuelve "), "{text}");
}

// spec: account-usage/header/every-account-signed-out [unit]
#[test]
fn a_provider_whose_accounts_are_all_signed_out_says_so() {
    let providers = [claude(vec![signed_out("Default"), signed_out("Trabajo"), stateless("Vieja", AccountStand::Disabled)])];
    assert_eq!(header(&providers, Lang::Es), said("Claude", "sin sesión", Level::Hot));
}

// spec: account-usage/header/waiting-provider-outranks-stopped-account [unit]
#[test]
fn a_provider_whose_new_work_waits_comes_before_one_stopped_account() {
    let providers = [claude(vec![at_its_limit("Default", None), working("Claude 2")]),
        provider(Provider::Codex, vec![at_its_limit("Codex", None)])];
    let (label, _, level, _) = header(&providers, Lang::Es);
    assert_eq!((label.as_str(), level), ("Codex", Level::Hot));
}

// spec: account-usage/header/stopped-account-outranks-low [unit]
#[test]
fn a_stopped_account_comes_before_another_provider_running_low() {
    let providers = [claude(vec![at_its_limit("Default", None), working("Claude 2")]),
        provider(Provider::Codex, vec![line("Codex", AccountStand::CanWork, Some(95.0), Some(5.0), None)])];
    assert_eq!(header(&providers, Lang::Es), said("Claude", "Default sin margen", Level::Warm));
}

// spec: account-usage/header/disabled-and-per-use-are-not-named [unit]
#[test]
fn disabled_and_pay_per_use_accounts_leave_the_header_alone() {
    let providers = [claude(vec![working("Default"), stateless("Vieja", AccountStand::Disabled), stateless("Facturas", AccountStand::PayPerUse)])];
    assert_eq!(header(&providers, Lang::Es), said("Claude", "con margen", Level::Calm));
}

// spec: account-usage/header/only-unmeasured [unit]
#[test]
fn a_provider_never_measured_is_not_said_to_have_room() {
    let providers = [provider(Provider::Antigravity, vec![never_measured_line("Default")])];
    assert_eq!(header(&providers, Lang::Es), ("Antigravity".into(), "sin medir".into(), Level::Calm, true));
    assert_eq!(header(&providers, Lang::En).1, "not measured");
}

// spec: account-usage/header/unmeasured-provider-is-not-promised [unit]
#[test]
fn the_line_under_the_header_promises_room_only_where_it_was_measured() {
    let providers = [claude(vec![working("Default")]), provider(Provider::Antigravity, vec![never_measured_line("Default")])];
    assert_eq!(header(&providers, Lang::Es), said("Uso", "con margen", Level::Calm));
    assert_eq!(usage_of(&providers, Lang::Es).detail.as_deref(), Some("Puedes seguir: Claude tiene margen"));
}

fn row(account: AccountLine, lang: Lang) -> GaugePart {
    usage_of(&[claude(vec![account, working("Otra")])], lang).parts.remove(0)
}

// spec: account-usage/account-row/today-share-line [unit]
#[test]
fn a_spent_share_of_today_says_what_was_spent_and_what_was_due() {
    let account = || line("Default", AccountStand::CanWork, Some(30.0), Some(10.0), Some((15.0, 14.0)));
    assert!(row(account(), Lang::Es).lines.contains(&"Hoy: 15 % gastado, tocaba 14 %".to_owned()));
    assert!(row(account(), Lang::En).lines.contains(&"Today: 15% spent, share was 14%".to_owned()));
}

// spec: account-usage/account-row/limit-is-named [unit]
#[test]
fn a_row_at_its_limit_says_which_limit_stopped_it() {
    for (limit, spanish, english) in [
        (Some(PlanLimit::Week), "En su límite semanal · vuelve", "At its weekly limit · back"),
        (Some(PlanLimit::FiveHour), "En su límite de 5 h · vuelve", "At its 5-hour limit · back"),
        (None, "En su límite · vuelve", "At its limit · back"),
    ] {
        let es = row(at_its_limit("Default", limit), Lang::Es);
        assert_eq!(es.text, "sin margen");
        assert!(es.lines[0].starts_with(spanish), "{:?}", es.lines);
        let en = row(at_its_limit("Default", limit), Lang::En);
        assert!(en.lines[0].starts_with(english), "{:?}", en.lines);
    }
}

// spec: account-usage/account-row/disabled-word [unit]
#[test]
fn a_disabled_account_is_called_disabled_with_no_figure_drawn() {
    let mut account = stateless("Codex", AccountStand::Disabled);
    account.measured_at = Some(NOW - 3 * HOUR);
    let es = row(account.clone(), Lang::Es);
    assert_eq!((es.text.as_str(), es.unmeasured, es.neutral, es.lines.len()), ("desactivada", true, true, 0));
    assert_eq!(row(account, Lang::En).text, "disabled");
}

// spec: account-usage/account-row/not-checked-word [unit]
#[test]
fn an_account_not_checked_yet_uses_the_words_of_the_accounts_screen() {
    let unchecked = || stateless("Default", AccountStand::CanWork);
    for (lang, state) in [(Lang::Es, "sin comprobar"), (Lang::En, "not checked yet")] {
        let part = row(unchecked(), lang);
        assert_eq!((part.text.as_str(), part.unmeasured, part.neutral), (state, true, true));
        assert_eq!(part.text, alondra_view_model::accounts::state_label(alondra_core::accounts::AccountState::Unchecked, lang));
    }
}

// spec: account-usage/account-row/never-measured [unit]
#[test]
fn an_account_never_measured_says_so_once() {
    let es = row(never_measured_line("Default"), Lang::Es);
    assert_eq!((es.text.as_str(), es.unmeasured, es.neutral), ("sin medir", true, true));
    assert!(es.lines.iter().all(|line| line != "Aún sin medir"), "{:?}", es.lines);
    assert_eq!(row(never_measured_line("Default"), Lang::En).text, "not measured");
}

// spec: account-usage/account-row/no-week-figure [unit]
#[test]
fn without_a_figure_for_the_week_there_is_no_bar_to_fill() {
    let mut no_percentage = at_its_limit("Default", None);
    no_percentage.week_percent = None;
    let per_use = row(stateless("Facturas", AccountStand::PayPerUse), Lang::Es);
    let out = row(signed_out("Trabajo"), Lang::Es);
    let limited = row(no_percentage, Lang::Es);
    for part in [&per_use, &out, &limited] {
        assert!(part.unmeasured, "{part:?}");
        assert_eq!(part.value, 0.0, "an app that does not know the mark draws no fill either");
    }
    assert_eq!((out.level, out.neutral, limited.level, limited.neutral), (Level::Hot, false, Level::Hot, false));
    assert!(per_use.neutral);
}

// spec: account-usage/account-row/measured-bar [unit]
#[test]
fn a_measured_week_fills_the_bar_with_what_is_left() {
    let part = row(working("Default"), Lang::Es);
    assert_eq!((part.value, part.unmeasured, part.neutral, part.level), (0.7, false, false, Level::Calm));
}
