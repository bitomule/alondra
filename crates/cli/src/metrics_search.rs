// implements: finished-work/usage
//! `alondra metrics search`: how much the orchestrator and the agents use the search of finished
//! work.
use std::time::Duration;

use alondra_core::metrics::finished_work::UseReport;
use alondra_core::metrics::report::Period;
use anyhow::{Result, bail};

use crate::client::Client;

pub fn run(period: &str, json: bool) -> Result<()> {
    let path = path(period)?;
    let report: UseReport = Client::new(Duration::from_secs(10)).get(&path)?;
    print!("{}", output(&report, period, json)?);
    Ok(())
}

fn path(period: &str) -> Result<String> {
    if Period::parse(period).is_none() {
        bail!(trf!("{period} is not a period: use 7d, 30d, 90d or all", "{period} no es un periodo: usa 7d, 30d, 90d o all"))
    }
    Ok(format!("/metrics/search?period={period}"))
}

fn output(report: &UseReport, period: &str, json: bool) -> Result<String> {
    if json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(&crate::version::with_warning(serde_json::to_value(report)?))?));
    }
    let header = ["", tr!("Searches", "Búsquedas"), tr!("With results", "Con resultados"), tr!("Opened", "Abiertos")].map(str::to_owned);
    let row = |name: &str, uses: alondra_core::metrics::finished_work::Uses| [name.to_owned(), uses.searches.to_string(), uses.found.to_string(), uses.opened.to_string()];
    let rows = [header, row(tr!("Orchestrator", "Orquestador"), report.orchestrator), row(tr!("Agents", "Agentes"), report.agents)];
    let widths: Vec<usize> = (0..rows[0].len()).map(|column| rows.iter().map(|row| row[column].chars().count()).max().unwrap_or(0)).collect();
    let mut out = format!("{}\n", trf!("Search of finished work · {period}", "Búsqueda en el trabajo terminado · {period}"));
    for row in &rows {
        let cells: Vec<String> = row.iter().zip(&widths).map(|(cell, width)| format!("{cell:<width$}")).collect();
        out.push_str(&format!("  {}\n", cells.join("  ").trim_end()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alondra_core::metrics::finished_work::Uses;

    const REPORT: UseReport = UseReport { orchestrator: Uses { searches: 12, found: 9, opened: 5 }, agents: Uses { searches: 3, found: 1, opened: 0 } };

    // spec: finished-work/usage/the-count-is-read-from-the-command-line [unit]
    #[test]
    fn the_json_carries_the_uses_of_the_period_asked() {
        for period in ["7d", "30d", "90d", "all"] {
            assert_eq!(path(period).unwrap(), format!("/metrics/search?period={period}"));
        }
        assert!(path("1y").is_err());
        let json: serde_json::Value = serde_json::from_str(&output(&REPORT, "30d", true).unwrap()).unwrap();
        assert_eq!(json["orchestrator"], serde_json::json!({"searches": 12, "found": 9, "opened": 5}));
        assert_eq!(json["agents"], serde_json::json!({"searches": 3, "found": 1, "opened": 0}));
    }

    #[test]
    fn the_text_lists_who_searched() {
        let text = output(&REPORT, "30d", false).unwrap();
        let lines: Vec<Vec<&str>> = text.lines().skip(2).map(|line| line.split_whitespace().skip(1).collect()).collect();
        assert_eq!(lines, [vec!["12", "9", "5"], vec!["3", "1", "0"]], "{text}");
    }
}
