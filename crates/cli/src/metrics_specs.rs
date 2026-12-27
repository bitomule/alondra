// implements: sdd-record
// implements: sdd-record/query/readable-text
//! `alondra metrics specs`: what each ended task of spec-driven work cost and how it went, with
//! tasks compared by their specs and by the model that implemented them.
use std::time::Duration;

use alondra_core::metrics::report::Period;
use alondra_core::metrics::sdd::{ENOUGH_TASKS, Group, SddReport};
use anyhow::{Result, bail};

use crate::client::Client;

pub fn run(period: &str, json: bool) -> Result<()> {
    let path = path(period)?;
    let report: SddReport = Client::new(Duration::from_secs(10)).get(&path)?;
    print!("{}", output(&report, json)?);
    Ok(())
}

fn path(period: &str) -> Result<String> {
    if Period::parse(period).is_none() {
        bail!(trf!("{period} is not a period: use 7d, 30d, 90d or all", "{period} no es un periodo: usa 7d, 30d, 90d o all"))
    }
    Ok(format!("/metrics/specs?period={period}"))
}

pub fn output(report: &SddReport, json: bool) -> Result<String> {
    if json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(&crate::version::with_warning(serde_json::to_value(report)?))?));
    }
    Ok(render(report))
}

fn money(value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_owned(), |dollars| format!("${dollars:.2}"))
}

fn number(value: f64) -> String {
    format!("{value:.1}")
}

fn percent(share: f64) -> String {
    format!("{:.0}%", share * 100.0)
}

fn table(out: &mut String, title: &str, groups: &[Group]) {
    if groups.is_empty() {
        return;
    }
    let header = [
        tr!("Group", "Grupo"), tr!("Tasks (count)", "Tareas (nº)"), tr!("Cost (median)", "Coste (mediana)"), tr!("Cost (average)", "Coste (media)"),
        tr!("To delivery (median, min)", "Hasta entrega (mediana, min)"), tr!("Validation rounds (average)", "Rondas de validación (media)"),
        tr!("Unmet caught (average)", "Incumplidas cazadas (media)"), tr!("Spec changes (average)", "Cambios de specs (media)"),
        tr!("Sent back (average)", "Devueltas (media)"), tr!("Rework (share of tasks)", "Retrabajo (% de tareas)"), tr!("Clean (share of tasks)", "Limpias (% de tareas)"),
    ].map(str::to_owned);
    let mut rows = vec![header.to_vec()];
    for group in groups {
        rows.push(vec![
            group.group.clone(), group.tasks.to_string(), money(group.cost_usd_median), money(group.cost_usd_average),
            group.minutes_to_delivery_median.map_or_else(|| "-".to_owned(), |minutes| format!("{minutes:.0}")),
            number(group.validation_rounds_average), number(group.unmet_before_delivery_average), number(group.amendments_requested_average),
            number(group.delivery_rejections_average), percent(group.rework_share), percent(group.clean_share),
        ]);
    }
    let widths: Vec<usize> = (0..rows[0].len()).map(|column| rows.iter().map(|row| row[column].chars().count()).max().unwrap_or(0)).collect();
    out.push_str(&format!("\n{title}\n"));
    for (index, row) in rows.iter().enumerate() {
        let cells: Vec<String> = row.iter().zip(&widths).map(|(cell, width)| format!("{cell:<width$}")).collect();
        out.push_str(&format!("  {}\n", cells.join("  ").trim_end()));
        if index > 0 && !groups[index - 1].enough {
            let (name, tasks) = (&groups[index - 1].group, groups[index - 1].tasks);
            let line = if tasks == 1 {
                trf!("{name}: 1 task, fewer than {ENOUGH_TASKS}: not enough to compare", "{name}: 1 tarea, menos de {ENOUGH_TASKS}: no bastan para comparar")
            } else {
                trf!("{name}: {tasks} tasks, fewer than {ENOUGH_TASKS}: not enough to compare", "{name}: {tasks} tareas, menos de {ENOUGH_TASKS}: no bastan para comparar")
            };
            out.push_str(&format!("    {line}\n"));
        }
    }
}

pub fn render(report: &SddReport) -> String {
    let period = &report.period;
    let mut out = format!("{}\n", trf!("Spec-driven work · {period}", "Trabajo con specs · {period}"));
    if report.tasks.is_empty() {
        out.push_str(tr!("No task ended in this period.\n", "Ninguna tarea terminó en este periodo.\n"));
        return out;
    }
    let count = report.tasks.len();
    out.push_str(&format!("{}\n", trf!("{count} tasks ended. Costs are the provider's estimate; a task whose cost is unknown stays out of the cost columns.",
        "{count} tareas terminadas. Los costes son la estimación del proveedor; una tarea sin coste conocido queda fuera de las columnas de coste.")));
    table(&mut out, tr!("By specs", "Por specs"), &report.comparison.by_specs);
    table(&mut out, tr!("By implementer model (tasks with approved specs)", "Por modelo del implementador (tareas con specs aprobadas)"), &report.comparison.by_implementer_model);
    out
}

#[cfg(test)]
#[path = "metrics_specs_tests.rs"]
mod tests;
