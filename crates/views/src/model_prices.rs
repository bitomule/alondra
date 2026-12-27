//! "Models and prices" of Settings: the switch of the automatic update, "Update now", what changed
//! lately and the price of each model with where it comes from.
// implements: settings-screen/models-and-prices
use super::{
    Item, Label, Notice, RenderContext, Style, Tone, View,
    action_id::Verb,
    common,
    text::{t, tf},
};
use alondra_core::model_label::model_name;
use alondra_core::model_prices::{PriceSource, UserMistake};
use alondra_view_model::Lang;
use alondra_view_model::models::{CheckOutcome, MODELS_KEY, ModelChange, ModelsSnapshot};

pub const KEY: &str = MODELS_KEY;
const JUST_NOW_MINUTES: i64 = 5;

/// Dollars with at least the two decimals of money, and more for the prices that need them.
pub(super) fn dollars(usd: f64, lang: Lang) -> String {
    let mut text = format!("{usd:.3}");
    if text.ends_with('0') {
        text.pop();
    }
    match lang {
        Lang::En => format!("${text}"),
        Lang::Es => format!("{} $", text.replace('.', ",")),
    }
}

fn in_out(input: f64, output: f64, lang: Lang) -> String {
    let (input, output) = (dollars(input, lang), dollars(output, lang));
    tf!(lang, "{input} in · {output} out", "{input} entrada · {output} salida")
}

fn source(source: PriceSource, lang: Lang) -> &'static str {
    match source {
        PriceSource::Yours => t!(lang, "your price", "tu precio"),
        PriceSource::Corrected => t!(lang, "corrected by Alondra", "corregido por Alondra"),
        PriceSource::Litellm => "LiteLLM",
        PriceSource::Shipped => t!(lang, "included in Alondra", "incluido en Alondra"),
    }
}

fn outcome(outcome: CheckOutcome, just_now: bool, lang: Lang) -> String {
    let failed = |why: &str| {
        let kept = t!(lang, "The last good copy is still in use.", "Se sigue usando la última copia buena.");
        format!("{why}. {kept}")
    };
    match outcome {
        CheckOutcome::Updated if just_now => t!(lang, "Updated just now", "Actualizado ahora mismo").into(),
        CheckOutcome::UpToDate if just_now => t!(lang, "Up to date, checked just now", "Al día, comprobado ahora mismo").into(),
        CheckOutcome::Updated | CheckOutcome::UpToDate => t!(lang, "Up to date", "Al día").into(),
        CheckOutcome::NoConnection => failed(t!(lang, "Couldn't update: no connection", "No se pudo actualizar: sin conexión")),
        CheckOutcome::Server(status) => failed(&tf!(lang, "Couldn't update: GitHub answered {status}", "No se pudo actualizar: GitHub respondió {status}")),
        CheckOutcome::Unreadable => failed(t!(lang, "The published catalog can't be read", "El catálogo publicado no se puede leer")),
        CheckOutcome::TooLarge => failed(t!(lang, "The published catalog is too large", "El catálogo publicado es demasiado grande")),
        CheckOutcome::Older => failed(t!(lang, "The published catalog is older than this one", "El catálogo publicado es más antiguo que este")),
        CheckOutcome::NeedsNewer => failed(t!(lang, "The published catalog needs a newer Alondra", "El catálogo publicado necesita una Alondra más nueva")),
        CheckOutcome::PricesUnusable => failed(t!(lang, "The public price list can't be used", "La lista pública de precios no se puede usar")),
    }
}

pub(super) fn ago(minutes: i64, lang: Lang) -> String {
    match minutes {
        minutes if minutes < 60 => tf!(lang, "{minutes} min ago", "hace {minutes} min"),
        minutes if minutes < 48 * 60 => {
            let hours = minutes / 60;
            tf!(lang, "{hours} h ago", "hace {hours} h")
        }
        minutes => {
            let days = minutes / (24 * 60);
            tf!(lang, "{days} d ago", "hace {days} d")
        }
    }
}

fn day(at: i64, lang: Lang) -> String {
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    // Civil date from days since 1970, in UTC.
    let days = at.div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days - era * 146_097;
    let year_of_era = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = ((month_from_march + 2) % 12) as usize;
    match lang {
        Lang::En => format!("{day} {}", EN[month]),
        Lang::Es => format!("{day} {}", ES[month]),
    }
}

fn change(change: &ModelChange, lang: Lang) -> String {
    match change {
        ModelChange::New { name, input, output } => {
            let price = in_out(*input, *output, lang);
            tf!(lang, "{name}: new, {price}", "{name}: nuevo, {price}")
        }
        ModelChange::Price { name, from, to } => {
            let [a, b] = from.map(|usd| dollars(usd, lang));
            let [c, d] = to.map(|usd| dollars(usd, lang));
            tf!(lang, "{name}: from {a} and {b} to {c} and {d}", "{name}: de {a} y {b} a {c} y {d}")
        }
        ModelChange::Renamed { from, to } => tf!(lang, "{from} is now called {to}", "{from} se llama ahora {to}"),
    }
}

fn mistake(mistake: &UserMistake, lang: Lang) -> String {
    match mistake {
        UserMistake::Unreadable => t!(lang, "models.toml can't be read: the other prices are used", "No se puede leer models.toml: se usan los demás precios").into(),
        UserMistake::NotPositive { model, field } => {
            let name = model_name(model);
            tf!(lang, "Your price for {name} is not valid: {field} has to be greater than 0", "Tu precio de {name} no vale: {field} tiene que ser mayor que 0")
        }
        UserMistake::Missing { model, field } => {
            let name = model_name(model);
            tf!(lang, "Your price for {name} is not valid: {field} is missing", "Tu precio de {name} no vale: falta {field}")
        }
    }
}

fn plain_row(id: &str, title: String, subtitle: Option<String>) -> super::Row {
    let mut row = common::row(id, KEY, super::Icon::Node, title, subtitle);
    row.link = None;
    row
}

fn list(mut section: super::Section) -> super::Section {
    section.style = Some(super::SectionStyle::List);
    section
}

fn update_section(context: &RenderContext<'_>, models: &ModelsSnapshot) -> super::Section {
    let lang = context.lang;
    let revision = context.domain.revision;
    let on = models.automatic;
    let mut switch = plain_row("automatic", t!(lang, "Update automatically", "Actualizar automáticamente").into(),
        Some(t!(lang, "Every 6 hours, from GitHub", "Cada 6 horas, desde GitHub").into()));
    switch.badges.push(Label {
        text: if on { t!(lang, "On", "Activado") } else { t!(lang, "Off", "Desactivado") }.into(),
        tone: if on { Tone::Success } else { Tone::Neutral },
        elapsed: None,
    });
    let label = if on { t!(lang, "Turn off", "Desactivar") } else { t!(lang, "Turn on", "Activar") };
    if let Some(mut action) = common::action(Verb::ModelsAutomatic, "view", revision, label, Style::Secondary) {
        action.option_id = Some(if on { "off" } else { "on" }.into());
        switch.actions.push(action);
    }
    let said = match (models.outcome, models.checked_minutes_ago) {
        (Some(result), Some(age)) => {
            let text = outcome(result, age < JUST_NOW_MINUTES, lang);
            if age < JUST_NOW_MINUTES { text } else { format!("{text} · {}", ago(age, lang)) }
        }
        _ => t!(lang, "Not checked yet", "Sin comprobar todavía").into(),
    };
    let mut check = plain_row("check", t!(lang, "Last check", "Última comprobación").into(), Some(said));
    let label = if models.checking { t!(lang, "Updating…", "Actualizando…") } else { t!(lang, "Update now", "Actualizar ahora") };
    if let Some(action) = common::action(Verb::ModelsCheck, "view", revision, label, Style::Secondary) {
        check.actions.push(action);
    }
    let mut items = vec![Item::Row(switch), Item::Row(check)];
    items.extend(models.mistakes.iter().map(|wrong| Item::Notice(Notice { text: mistake(wrong, lang), tone: Tone::Warning, action: None })));
    list(common::section("update", None, items))
}

pub(super) fn build(context: &RenderContext<'_>) -> View {
    let lang = context.lang;
    let mut view = common::view(KEY, KEY, Some(t!(lang, "Models and prices", "Modelos y precios").into()), context, vec![]);
    let Some(models) = context.live.model_prices.as_ref() else { return view };
    view.sections.push(update_section(context, models));
    let changes = if models.changes.is_empty() {
        vec![Item::Notice(Notice { text: t!(lang, "Nothing has changed yet", "Aún no ha cambiado nada").into(), tone: Tone::Neutral, action: None })]
    } else {
        models.changes.iter().enumerate().map(|(index, entry)| {
            let mut row = plain_row(&format!("change:{index}"), change(&entry.change, lang), None);
            row.trailing = Some(super::Trailing::Text { text: day(entry.at, lang) });
            Item::Row(row)
        }).collect()
    };
    view.sections.push(list(common::section("changes", Some(t!(lang, "Recent changes", "Cambios recientes").into()), changes)));
    let mut rows: Vec<Item> = models.rows.iter().map(|model| {
        let price = match model.price {
            Some((input, output, from)) => format!("{} · {}", in_out(input, output, lang), source(from, lang)),
            None => t!(lang, "No price", "Sin precio").into(),
        };
        Item::Row(plain_row(&model.id, model.name.clone(), Some(price)))
    }).collect();
    rows.push(Item::Notice(Notice {
        text: t!(lang, "Claude tasks keep the cost Claude Code gives. Your own prices go in ~/.alondra/models.toml",
            "Las tareas de Claude conservan el coste que da Claude Code. Tus precios van en ~/.alondra/models.toml").into(),
        tone: Tone::Neutral,
        action: None,
    }));
    view.sections.push(list(common::section("prices", Some(t!(lang, "Prices per million tokens", "Precios por millón de tokens").into()), rows)));
    view.summary = Some(if models.automatic { t!(lang, "Updated automatically", "Se actualizan solos") } else { t!(lang, "Automatic update off", "Actualización automática apagada") }.into());
    view
}

#[cfg(test)]
#[path = "model_prices_tests.rs"]
mod tests;
