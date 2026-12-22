// implements: account-usage
//! The usage readout the clients draw: one gauge for every provider's room and one part per
//! account (`specs/account-usage/`).

use super::reset_time;
use alondra_core::Millis;
use alondra_core::accounts::Provider;
use alondra_core::usage::{self, AccountLine, AccountStand, PlanLimit, ProviderUsage, UsageState};
use alondra_view_model::{Gauge, GaugePart, Lang, Level};

/// A reading older than this is shown with its age: turns refresh it every few minutes while a
/// node works, so an hour without one means no node has run, and the 5-hour window can have moved
/// by tens of points.
const STALE_READING_MS: Millis = 60 * 60 * 1000;

fn reading_age(measured_at: Millis, now: Millis, lang: Lang) -> Option<String> {
    let age = now - measured_at;
    if age <= STALE_READING_MS {
        return None;
    }
    let hours = (age as f64 / STALE_READING_MS as f64).round() as i64;
    let (amount, unit) = if hours >= 48 { (hours / 24, "d") } else { (hours, "h") };
    Some(match lang {
        Lang::En => format!("measured {amount} {unit} ago"),
        Lang::Es => format!("medido hace {amount} {unit}"),
    })
}

/// What the header speaks about, from the most serious to the least.
enum Headline<'a> {
    /// No account of the provider can take work.
    Waiting(&'a ProviderUsage),
    /// An account is stopped while its provider can still work; `more` counts its other stopped ones.
    Stopped { provider: &'a ProviderUsage, first: &'a AccountLine, more: usize },
    /// Each provider stands as its best account.
    Standing(&'a ProviderUsage, UsageState),
    /// No account was ever measured, so none is said to have room.
    Unmeasured(&'a ProviderUsage),
}

fn never_measured(line: &AccountLine) -> bool {
    line.stand == AccountStand::CanWork && line.state.is_some() && line.measured_at.is_none()
}

fn measured(provider: &ProviderUsage) -> bool {
    provider.accounts.iter().any(|line| line.state.is_some() && !never_measured(line))
}

fn headline(providers: &[ProviderUsage]) -> Option<Headline<'_>> {
    let (worst, state) = usage::worst(providers)?;
    if state == UsageState::Out {
        return Some(Headline::Waiting(worst));
    }
    for provider in providers {
        let mut stopped = provider.accounts.iter().filter(|line| line.state == Some(UsageState::Out));
        if let Some(first) = stopped.next() {
            return Some(Headline::Stopped { provider, first, more: stopped.count() });
        }
    }
    if state != UsageState::WithRoom {
        return Some(Headline::Standing(worst, state));
    }
    Some(match providers.iter().filter(|provider| measured(provider)).next_back() {
        Some(provider) => Headline::Standing(provider, UsageState::WithRoom),
        None => Headline::Unmeasured(worst),
    })
}

/// Every provider's room in one gauge, saying the most serious thing among its accounts.
pub(super) fn usage_gauge(providers: &[ProviderUsage], lang: Lang, now: Millis) -> Option<Gauge> {
    let headline = headline(providers)?;
    let (subject, text, detail, level) = match &headline {
        Headline::Waiting(provider) => waiting(providers, provider, lang, now),
        Headline::Stopped { provider, first, more } => stopped(provider, first, *more, lang),
        Headline::Standing(provider, state) => standing(providers, provider, *state, lang),
        Headline::Unmeasured(provider) => (*provider, unmeasured_word(lang).to_owned(), None, Level::Calm),
    };
    let unmeasured = matches!(headline, Headline::Unmeasured(_));
    let about_everyone = matches!(headline, Headline::Standing(_, UsageState::WithRoom) | Headline::Unmeasured(_));
    let label = if about_everyone && providers.len() > 1 {
        match lang { Lang::En => "Usage", Lang::Es => "Uso" }.to_owned()
    } else {
        provider_name(subject.provider).to_owned()
    };
    let best = subject.accounts.iter().filter(|line| line.state.is_some()).min_by_key(|line| line.state);
    Some(Gauge {
        id: "usage".into(),
        label,
        value: best.and_then(|line| line.margin).unwrap_or(0.0),
        text,
        detail,
        level,
        neutral: unmeasured,
        parts: providers
            .iter()
            .flat_map(|provider| provider.accounts.iter().map(|line| account_part(provider.provider, line, lang, now)))
            .collect(),
    })
}

type Said<'a> = (&'a ProviderUsage, String, Option<String>, Level);

fn names(providers: &[&ProviderUsage], lang: Lang) -> String {
    let names: Vec<_> = providers.iter().map(|provider| provider_name(provider.provider)).collect();
    match (names.split_last(), lang) {
        (Some((last, [])), _) => (*last).to_owned(),
        (Some((last, rest)), Lang::En) => format!("{} and {last}", rest.join(", ")),
        (Some((last, rest)), Lang::Es) => format!("{} y {last}", rest.join(", ")),
        (None, _) => String::new(),
    }
}

fn waiting<'a>(providers: &[ProviderUsage], provider: &'a ProviderUsage, lang: Lang, now: Millis) -> Said<'a> {
    let name = provider_name(provider.provider);
    let signed_out = provider.accounts.iter().filter(|line| line.state.is_some()).all(|line| line.stand == AccountStand::SignedOut);
    let back = provider.back_at().filter(|back| *back > now);
    let mut text = if signed_out { signed_out_word(lang) } else { state_word(UsageState::Out, lang) }.to_owned();
    if let Some(back) = back {
        let at = reset_time::clock_or_day(back, now, reset_time::local_offset_secs, lang);
        text.push_str(&match lang { Lang::En => format!(" · back {at}"), Lang::Es => format!(" · vuelve {at}") });
    }
    let until = back.map(|back| reset_time::five_hour_reset(back, now, reset_time::local_offset_secs, lang));
    let mut detail = match lang {
        Lang::En if signed_out => format!("{name} is signed out: its new tasks wait"),
        Lang::Es if signed_out => format!("{name} sin sesión: sus tareas nuevas esperan"),
        Lang::En => format!("{name} has no room: its new tasks wait"),
        Lang::Es => format!("{name} no tiene margen: sus tareas nuevas esperan"),
    };
    if let Some(until) = until {
        detail.push_str(&match lang { Lang::En => format!(" · back {until}"), Lang::Es => format!(" · vuelve {until}") });
    }
    let going_on: Vec<_> = providers.iter().filter(|other| other.provider != provider.provider && other.state().is_some_and(|state| state != UsageState::Out)).collect();
    if !going_on.is_empty() {
        let who = names(&going_on, lang);
        detail.push_str(&match (lang, going_on.len()) {
            (Lang::En, 1) => format!(" · {who} goes on"),
            (Lang::En, _) => format!(" · {who} go on"),
            (Lang::Es, 1) => format!(" · {who} sigue"),
            (Lang::Es, _) => format!(" · {who} siguen"),
        });
    }
    (provider, text, Some(detail), Level::Hot)
}

fn stopped<'a>(provider: &'a ProviderUsage, first: &AccountLine, more: usize, lang: Lang) -> Said<'a> {
    let account = &first.name;
    let signed_out = first.stand == AccountStand::SignedOut;
    let mut text = match lang {
        Lang::En if signed_out => format!("{account} is signed out"),
        Lang::En => format!("{account} has no room"),
        Lang::Es if signed_out => format!("{account} {}", signed_out_word(lang)),
        Lang::Es => format!("{account} {}", state_word(UsageState::Out, lang)),
    };
    if more > 0 {
        text.push_str(&match lang { Lang::En => format!(", and {more} more"), Lang::Es => format!(" y {more} más") });
    }
    let why = if signed_out {
        signed_out_word(lang).to_owned()
    } else {
        let held = at_limit(first.limit, lang);
        match lang { Lang::En => format!("at its {held}"), Lang::Es => format!("en su {held}") }
    };
    let name = provider_name(provider.provider);
    let detail = match lang {
        Lang::En if signed_out => format!("{account} is {why} · sign in: the work that falls on it waits"),
        Lang::Es if signed_out => format!("{account} {why} · inicia sesión: el trabajo que le toca espera"),
        Lang::En => format!("{account} is {why} · new work goes on in {name}'s other accounts"),
        Lang::Es => format!("{account} {why} · el trabajo nuevo sigue en las demás cuentas de {name}"),
    };
    (provider, text, Some(detail), Level::Warm)
}

fn standing<'a>(providers: &[ProviderUsage], provider: &'a ProviderUsage, state: UsageState, lang: Lang) -> Said<'a> {
    let name = provider_name(provider.provider);
    let detail = match (state, lang) {
        (UsageState::WithRoom, _) => {
            let with_room: Vec<_> = providers.iter().filter(|provider| measured(provider)).collect();
            let who = names(&with_room, lang);
            match (lang, with_room.len()) {
                (Lang::En, 1) => format!("You can go on: {who} has room"),
                (Lang::En, _) => format!("You can go on: {who} have room"),
                (Lang::Es, 1) => format!("Puedes seguir: {who} tiene margen"),
                (Lang::Es, _) => format!("Puedes seguir: {who} tienen margen"),
            }
        }
        (UsageState::OverPace, Lang::En) => format!("{name} is over today's pace: going on spends part of the coming days"),
        (UsageState::OverPace, Lang::Es) => format!("{name} va por encima del ritmo de hoy: seguir gasta parte de los próximos días"),
        (UsageState::Low, Lang::En) => format!("{name} is running low: its accounts are close to their limit"),
        (UsageState::Low, Lang::Es) => format!("A {name} le queda poco margen: sus cuentas están cerca de su límite"),
        (UsageState::Out, Lang::En) => format!("{name} has no room: its new tasks wait"),
        (UsageState::Out, Lang::Es) => format!("{name} no tiene margen: sus tareas nuevas esperan"),
    };
    (provider, state_word(state, lang).to_owned(), Some(detail), state_level(Some(state)))
}

fn provider_name(provider: Provider) -> &'static str {
    provider.display_name()
}

fn state_word(state: UsageState, lang: Lang) -> &'static str {
    match (state, lang) {
        (UsageState::WithRoom, Lang::En) => "with room",
        (UsageState::WithRoom, Lang::Es) => "con margen",
        (UsageState::OverPace, Lang::En) => "over pace",
        (UsageState::OverPace, Lang::Es) => "por encima del ritmo",
        (UsageState::Low, Lang::En) => "running low",
        (UsageState::Low, Lang::Es) => "queda poco",
        (UsageState::Out, Lang::En) => "no room",
        (UsageState::Out, Lang::Es) => "sin margen",
    }
}

fn signed_out_word(lang: Lang) -> &'static str {
    match lang { Lang::En => "signed out", Lang::Es => "sin sesión" }
}

fn unmeasured_word(lang: Lang) -> &'static str {
    match lang { Lang::En => "not measured", Lang::Es => "sin medir" }
}

/// The limit as the pace card names it.
fn at_limit(limit: Option<PlanLimit>, lang: Lang) -> &'static str {
    match (limit, lang) {
        (Some(PlanLimit::Week), Lang::En) => "weekly limit",
        (Some(PlanLimit::Week), Lang::Es) => "límite semanal",
        (Some(PlanLimit::FiveHour), Lang::En) => "5-hour limit",
        (Some(PlanLimit::FiveHour), Lang::Es) => "límite de 5 h",
        (None, Lang::En) => "limit",
        (None, Lang::Es) => "límite",
    }
}

fn state_level(state: Option<UsageState>) -> Level {
    match state {
        None | Some(UsageState::WithRoom) => Level::Calm,
        Some(UsageState::OverPace | UsageState::Low) => Level::Warm,
        Some(UsageState::Out) => Level::Hot,
    }
}

fn account_part(provider: Provider, line: &AccountLine, lang: Lang, now: Millis) -> GaugePart {
    let whole = |percent: f64| percent.round();
    let mut lines = Vec::new();
    let text = match (&line.stand, line.state) {
        (AccountStand::PayPerUse, _) => {
            lines.push(match lang {
                Lang::En => "Paid per use: only requests that choose it run on it".to_owned(),
                Lang::Es => "De pago por uso: solo la usan las peticiones que la eligen".to_owned(),
            });
            match lang { Lang::En => "per use", Lang::Es => "por uso" }.to_owned()
        }
        (AccountStand::Disabled, _) => match lang { Lang::En => "disabled", Lang::Es => "desactivada" }.to_owned(),
        (AccountStand::SignedOut, _) => {
            let hint = match &line.sign_in {
                Some(command) => alondra_view_model::accounts::command_hint(provider, command, lang),
                None => alondra_view_model::accounts::named_hint(provider, &line.name, lang),
            };
            lines.push(match lang {
                Lang::En => format!("Signed out. {hint}"),
                Lang::Es => format!("Sin sesión. {hint}"),
            });
            signed_out_word(lang).to_owned()
        }
        (AccountStand::AtLimit { until }, _) => {
            let held = at_limit(line.limit, lang);
            let mut held = match lang { Lang::En => format!("At its {held}"), Lang::Es => format!("En su {held}") };
            if let Some(until) = until.filter(|until| *until > now) {
                let at = reset_time::five_hour_reset(until, now, reset_time::local_offset_secs, lang);
                held.push_str(&match lang { Lang::En => format!(" · back {at}"), Lang::Es => format!(" · vuelve {at}") });
            }
            lines.push(held);
            state_word(UsageState::Out, lang).to_owned()
        }
        (AccountStand::CanWork, None) => {
            lines.push(match lang {
                Lang::En => "Alondra has not checked this account yet".to_owned(),
                Lang::Es => "Alondra aún no ha comprobado esta cuenta".to_owned(),
            });
            match lang { Lang::En => "not checked yet", Lang::Es => "sin comprobar" }.to_owned()
        }
        (AccountStand::CanWork, state) => {
            if let Some(week) = line.week_percent {
                let left = whole(100.0 - week);
                let reset = line.week_resets_at.filter(|reset| *reset > now)
                    .map(|reset| reset_time::reset_day_and_time(reset, now, reset_time::local_offset_secs, lang));
                lines.push(match (reset, lang) {
                    (Some(reset), Lang::En) => format!("{left}% of the week left · resets {reset}"),
                    (Some(reset), Lang::Es) => format!("Le queda el {left} % de la semana · se reinicia {reset}"),
                    (None, Lang::En) => format!("{left}% of the week left"),
                    (None, Lang::Es) => format!("Le queda el {left} % de la semana"),
                });
            }
            if let Some((spent, share)) = line.spent_todays_share() {
                lines.push(match lang {
                    Lang::En => format!("Today: {}% spent, share was {}%", whole(spent), whole(share)),
                    Lang::Es => format!("Hoy: {} % gastado, tocaba {} %", whole(spent), whole(share)),
                });
            }
            let week_low = line.week_percent.is_some_and(|week| week > 100.0 * (1.0 - usage::LOW_WEEK_LEFT));
            if state == Some(UsageState::Low) && !week_low {
                let reset = line.five_hour_resets_at.filter(|reset| *reset > now)
                    .map(|reset| reset_time::five_hour_reset(reset, now, reset_time::local_offset_secs, lang));
                lines.push(match (reset, lang) {
                    (Some(reset), Lang::En) => format!("The 5-hour window is nearly full · frees up {reset}"),
                    (Some(reset), Lang::Es) => format!("La ventana de 5 h está casi llena · se libera {reset}"),
                    (None, Lang::En) => "The 5-hour window is nearly full".to_owned(),
                    (None, Lang::Es) => "La ventana de 5 h está casi llena".to_owned(),
                });
            }
            if never_measured(line) {
                unmeasured_word(lang).to_owned()
            } else {
                state_word(state.unwrap_or(UsageState::WithRoom), lang).to_owned()
            }
        }
    };
    if let Some(age) = line.state.and(line.measured_at).and_then(|measured_at| reading_age(measured_at, now, lang)) {
        let mut chars = age.chars();
        lines.push(chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default());
    }
    let figure = line.state.and(line.week_percent);
    let neutral = line.state.is_none() || never_measured(line);
    GaugePart {
        label: line.name.clone(),
        value: figure.map_or(0.0, |week| (1.0 - week / 100.0).clamp(0.0, 1.0)),
        text,
        detail: (!lines.is_empty()).then(|| lines.join(" · ")),
        level: if neutral { Level::Calm } else { state_level(line.state) },
        unmeasured: figure.is_none() || never_measured(line),
        neutral,
        group: Some(provider_name(provider).to_owned()),
        lines,
    }
}

#[cfg(test)]
#[cfg(not(feature = "real-hosts"))]
#[path = "usage_gauge_tests.rs"]
pub(super) mod tests;
