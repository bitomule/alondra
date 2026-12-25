// implements: metrics-report
//! The words of the metrics report: the screen and `alondra metrics` print the same ones.
use crate::text::{t, tf, Lang};
use alondra_core::metrics::report::{Compare, Group, Metric, MetricsReport, Period, Unit, Value, UNRECORDED};
use alondra_core::model_label::{is_unversioned, model_name, version_key};

pub use alondra_core::metrics::report::KEY;

const SUMMARY: &[Metric] = &[Metric::Tasks, Metric::Clean, Metric::ChangeRounds, Metric::ValidationSentBack,
    Metric::SentBackFailingSuite, Metric::ScenariosFailedTwice, Metric::Interventions, Metric::Reopened, Metric::Relaunched,
    Metric::Cancelled, Metric::TokensPerMergedTask, Metric::TurnsPerValidationRound, Metric::TurnsPerSession, Metric::LongSessions,
    Metric::Answers, Metric::AnswerWait, Metric::ColdAnswerResumes];
const COST: &[Metric] = &[Metric::CostTotal, Metric::CostPerTask, Metric::MedianCostPerTask, Metric::CostPerPr,
    Metric::CostPerLine, Metric::CostPerSession];
const TOKENS_AND_STEPS: &[Metric] = &[Metric::InputTokens, Metric::OutputTokens, Metric::CacheReadTokens,
    Metric::CacheWriteTokens, Metric::StepsPerTask, Metric::MedianSteps, Metric::IdleSteps];
const TIME: &[Metric] = &[Metric::TaskTime, Metric::Working, Metric::WaitingForYou, Metric::Queued, Metric::Blocked];

/// The figures as the screen groups them, each group with its id and title.
pub fn sections(lang: Lang) -> [(&'static str, &'static str, &'static [Metric]); 4] {
    [
        ("summary", t!(lang, "Summary", "Resumen"), SUMMARY),
        ("cost", t!(lang, "Cost", "Coste"), COST),
        ("tokens_and_steps", t!(lang, "Tokens and steps", "Tokens y pasos"), TOKENS_AND_STEPS),
        ("time", t!(lang, "Time", "Tiempo"), TIME),
    ]
}

pub fn label(metric: Metric, lang: Lang) -> &'static str {
    match metric {
        Metric::Tasks => t!(lang, "Tasks ended", "Tareas terminadas"),
        Metric::Clean => t!(lang, "Done with no rework", "Sin retrabajo"),
        Metric::ChangeRounds => t!(lang, "Change rounds per task (average)", "Rondas de cambios por tarea (media)"),
        Metric::ValidationSentBack => t!(lang, "Validation rounds sent back per validated task (average)",
            "Rondas de validación devueltas por tarea validada (media)"),
        Metric::SentBackFailingSuite => t!(lang, "Sent back with a failing suite", "Devueltas con una suite fallando"),
        Metric::ScenariosFailedTwice => t!(lang, "Scenarios that failed twice", "Escenarios que fallaron dos veces"),
        Metric::Interventions => t!(lang, "Your interventions per task (average)", "Intervenciones tuyas por tarea (media)"),
        Metric::Reopened => t!(lang, "Reopened", "Reabiertas"),
        Metric::Relaunched => t!(lang, "Relaunched", "Relanzadas"),
        Metric::Cancelled => t!(lang, "Cancelled", "Canceladas"),
        Metric::TokensPerMergedTask => t!(lang, "Tokens per merged task (average)", "Tokens por tarea fusionada (media)"),
        Metric::TurnsPerValidationRound => t!(lang, "Turns per validation round (average)", "Turnos por ronda de validación (media)"),
        Metric::TurnsPerSession => t!(lang, "Turns per session (median)", "Turnos por sesión (mediana)"),
        Metric::LongSessions => t!(lang, "Sessions over 300 turns", "Sesiones de más de 300 turnos"),
        Metric::Answers => t!(lang, "Answers", "Respuestas"),
        Metric::AnswerWait => t!(lang, "Wait after an answer (median)", "Espera tras una respuesta (mediana)"),
        Metric::ColdAnswerResumes => t!(lang, "Cold resumes after an answer", "Reanudaciones en frío tras una respuesta"),
        Metric::CostTotal => t!(lang, "Total", "Total"),
        Metric::CostPerTask => t!(lang, "Per task (average)", "Por tarea (media)"),
        Metric::MedianCostPerTask => t!(lang, "Per task (median)", "Por tarea (mediana)"),
        Metric::CostPerPr => t!(lang, "Per merged PR (average)", "Por PR fusionado (media)"),
        Metric::CostPerLine => t!(lang, "Per changed line (average)", "Por línea cambiada (media)"),
        Metric::CostPerSession => t!(lang, "Per session (average)", "Por sesión (media)"),
        Metric::InputTokens => t!(lang, "Input", "Entrada"),
        Metric::OutputTokens => t!(lang, "Output", "Salida"),
        Metric::CacheReadTokens => t!(lang, "Cache read", "Caché leída"),
        Metric::CacheWriteTokens => t!(lang, "Cache written", "Caché escrita"),
        Metric::StepsPerTask => t!(lang, "Steps per task (average)", "Pasos por tarea (media)"),
        Metric::MedianSteps => t!(lang, "Steps per task (median)", "Pasos por tarea (mediana)"),
        Metric::IdleSteps => t!(lang, "Steps that only look or wait", "Pasos que solo miran o esperan"),
        Metric::TaskTime => t!(lang, "Time per task (median)", "Tiempo por tarea (mediana)"),
        Metric::Working => t!(lang, "Working, per task (average)", "Trabajando, por tarea (media)"),
        Metric::WaitingForYou => t!(lang, "Waiting for you, per task (average)", "Esperando por ti, por tarea (media)"),
        Metric::Queued => t!(lang, "Queued, per task (average)", "En cola, por tarea (media)"),
        Metric::Blocked => t!(lang, "Blocked, per task (average)", "Bloqueada, por tarea (media)"),
    }
}

fn decimals(value: f64, places: usize, lang: Lang) -> String {
    let text = format!("{value:.places$}");
    match lang {
        Lang::En => text,
        Lang::Es => text.replace('.', ","),
    }
}

/// Spanish writes four figures together and groups from five on: `7300`, `12.300`.
fn spanish_integer(value: u64) -> String {
    let mut text = value.to_string();
    if value >= 10_000 {
        for at in (1..=(text.len() - 1) / 3).map(|group| text.len() - 3 * group).collect::<Vec<_>>() {
            text.insert(at, '.');
        }
    }
    text
}

/// A value in its unit, as both the screen and the CLI write it.
pub fn shown(unit: Unit, value: f64, lang: Lang) -> String {
    match unit {
        Unit::Count => format!("{value:.0}"),
        Unit::Rate => decimals(value, 1, lang),
        Unit::SparseRate if value == 0.0 => "0".into(),
        Unit::SparseRate => decimals(value, 1, lang),
        Unit::Percent => match lang {
            Lang::En => format!("{value:.0}%"),
            Lang::Es => format!("{value:.0} %"),
        },
        Unit::Micros => {
            let dollars = value / 1_000_000.0;
            let places = if dollars >= 100.0 { 0 } else if dollars >= 0.1 || dollars == 0.0 { 2 } else { 4 };
            match lang {
                Lang::En => format!("${}", decimals(dollars, places, lang)),
                Lang::Es => format!("{} $", decimals(dollars, places, lang)),
            }
        }
        Unit::Tokens => match value {
            v if v < 1_000.0 => format!("{v:.0}"),
            v if v < 1_000_000.0 => format!("{:.0}k", v / 1_000.0),
            v if lang == Lang::Es && v >= 999_950_000.0 => format!("{} M", spanish_integer((v / 1_000_000.0).round() as u64)),
            v if v < 1_000_000_000.0 => match lang {
                Lang::En => format!("{}M", decimals(v / 1_000_000.0, 1, lang)),
                Lang::Es => format!("{} M", decimals(v / 1_000_000.0, 1, lang)),
            },
            v => format!("{} B", decimals(v / 1_000_000_000.0, 2, lang)),
        },
        Unit::Millis => {
            let minutes = value / 60_000.0;
            if minutes < 90.0 {
                format!("{minutes:.0} min")
            } else if minutes < 48.0 * 60.0 {
                format!("{} h", decimals(minutes / 60.0, 1, lang))
            } else {
                format!("{} d", decimals(minutes / 1_440.0, 1, lang))
            }
        }
    }
}

/// «A · before B (±x %)», or «A · Opus 5.5: B (±x %)» beside another version, a share moving in
/// points, or only A when nothing is compared.
pub fn compared(value: &Value, compare: &Compare, lang: Lang) -> String {
    let unit = value.metric.unit();
    let now = value.value.map_or_else(|| "—".to_owned(), |v| shown(unit, v, lang));
    let Some(before) = value.previous else { return now };
    let moved = match unit {
        Unit::Percent => value.value.and_then(|current| points(current, before, lang)),
        _ => value.change.filter(|change| change.abs() >= 0.5).map(|change| match lang {
            Lang::En => format!("{change:+.0}%"),
            Lang::Es => format!("{change:+.0} %"),
        }),
    };
    let before = shown(unit, before, lang);
    let text = match compare {
        Compare::Model(model) => format!("{now} · {}: {before}", model_title(model, lang)),
        _ => tf!(lang, "{now} · before {before}", "{now} · antes {before}"),
    };
    match moved {
        Some(moved) => format!("{text} ({moved})"),
        None => text,
    }
}

/// How far a share moved, as the difference of the two figures as they are written.
fn points(now: f64, before: f64, lang: Lang) -> Option<String> {
    let written = |share: f64| format!("{share:.0}").parse::<i64>().ok();
    let moved = written(now)? - written(before)?;
    let unit = match moved.abs() {
        0 => return None,
        1 => t!(lang, "point", "punto"),
        _ => t!(lang, "points", "puntos"),
    };
    Some(format!("{moved:+} {unit}"))
}

pub fn period_label(period: Period, lang: Lang) -> &'static str {
    match period {
        Period::Week => t!(lang, "Last 7 days", "Últimos 7 días"),
        Period::Month => t!(lang, "Last 30 days", "Últimos 30 días"),
        Period::Quarter => t!(lang, "Last 90 days", "Últimos 90 días"),
        Period::All => t!(lang, "All time", "Todo"),
    }
}

pub fn compare_label(compare: &Compare, lang: Lang) -> String {
    match compare {
        Compare::Previous => t!(lang, "The period before", "El periodo anterior").into(),
        Compare::Release(version) => tf!(lang, "Since version {version}, against as long before", "Desde la versión {version}, frente al mismo tiempo antes"),
        Compare::Date(day) => tf!(lang, "Since {day}, against as long before", "Desde el {day}, frente al mismo tiempo antes"),
        Compare::Model(model) => {
            let name = model_title(model, lang);
            tf!(lang, "{name}, same period", "{name}, en el mismo periodo")
        }
        Compare::None => t!(lang, "Nothing", "Nada").into(),
    }
}

fn unrecorded(family: &str, lang: Lang) -> String {
    let name = model_name(family);
    tf!(lang, "{name} (version not recorded)", "{name} (versión sin registrar)")
}

/// A model filter as the user reads it.
pub fn model_title(filter: &str, lang: Lang) -> String {
    match filter.strip_prefix(UNRECORDED) {
        Some(family) => unrecorded(family, lang),
        None => model_name(&version_key(filter)),
    }
}

/// A row of the models: its exact version, or that nobody recorded it, and its effort.
pub fn model_group_name(group: &Group, lang: Lang) -> String {
    let name = match group.name.as_str() {
        "" => t!(lang, "Unknown", "Desconocido").to_owned(),
        key if is_unversioned(key) => unrecorded(key, lang),
        key => model_name(key),
    };
    with_effort(name, group, lang)
}

/// A group as a row names it.
pub fn group_name(group: &Group, lang: Lang) -> String {
    let name = if group.name.is_empty() { t!(lang, "Unknown", "Desconocido").to_owned() } else { group.name.clone() };
    with_effort(name, group, lang)
}

fn with_effort(name: String, group: &Group, lang: Lang) -> String {
    match group.effort.as_deref() {
        Some(effort) => format!("{name} · {}", crate::text::effort_label(effort, lang).unwrap_or(effort)),
        None => name,
    }
}

/// How many tasks a group has, how many went with no rework and what each cost.
pub fn group_summary(group: &Group, lang: Lang) -> String {
    let figures = &group.figures;
    let tasks = figures.sums.tasks;
    let mut parts = vec![match (tasks, lang) {
        (1, Lang::En) => "1 task".to_owned(),
        (1, Lang::Es) => "1 tarea".to_owned(),
        _ => tf!(lang, "{tasks} tasks", "{tasks} tareas"),
    }];
    if let Some(clean) = figures.value(Metric::Clean) {
        let clean = shown(Unit::Percent, clean, lang);
        parts.push(tf!(lang, "{clean} no rework", "{clean} sin retrabajo"));
    }
    if let Some(cost) = figures.value(Metric::CostPerTask) {
        let cost = shown(Unit::Micros, cost, lang);
        parts.push(if figures.sums.estimated_cost_micros > 0 {
            tf!(lang, "{cost} per task on average, estimated", "{cost} de media por tarea, estimado")
        } else {
            tf!(lang, "{cost} per task on average", "{cost} de media por tarea")
        });
    }
    parts.join(" · ")
}

/// «Provider's estimate, not your bill · measured in N of M tasks».
pub fn estimate_notice(report: &MetricsReport, lang: Lang) -> String {
    let (measured, tasks) = (report.figures.sums.measured, report.figures.sums.tasks);
    let notice = match (tasks, lang) {
        (1, Lang::En) => format!("Provider's estimate, not your bill · measured in {measured} of 1 task"),
        (1, Lang::Es) => format!("Estimación del proveedor, no la factura · medido en {measured} de 1 tarea"),
        _ => tf!(lang, "Provider's estimate, not your bill · measured in {measured} of {tasks} tasks",
            "Estimación del proveedor, no la factura · medido en {measured} de {tasks} tareas"),
    };
    if report.estimated_cost_micros == 0 {
        return notice;
    }
    let cost = shown(Unit::Micros, report.estimated_cost_micros as f64, lang);
    notice + &tf!(lang, " · {cost} of the cost is estimated by Alondra", " · {cost} del coste los ha estimado Alondra")
}

