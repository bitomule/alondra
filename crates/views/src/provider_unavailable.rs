// implements: account-usage
//! Why a task runs elsewhere when a provider could not take it, said in the words of the usage
//! screen from that provider's accounts as they are now (`specs/account-usage/`).

use super::RenderContext;
use crate::text::{Lang, tf};
use alondra_core::Millis;
use alondra_core::accounts::{AccountStatus, Provider};
use alondra_core::usage::{self, AccountStand, AccountUsage, Share};

pub(super) fn head_for(provider: Provider, context: &RenderContext<'_>) -> String {
    head(provider, &context.index.accounts(), &context.index.account_usage(), context.live.observed_at, context.lang)
}

fn head(provider: Provider, accounts: &[AccountStatus], readings: &[AccountUsage], now: Option<Millis>, lang: Lang) -> String {
    let name = super::accounts::provider_name(provider);
    let was_unavailable = || tf!(lang, "{name} was not available for this task", "{name} no estaba disponible para esta tarea", name = name);
    let Some(now) = now else { return was_unavailable() };
    let lines = usage::account_lines(provider, accounts, readings, Share::of(1.0), now, "");
    if lines.is_empty() || lines.iter().any(|line| line.stand == AccountStand::CanWork) {
        return was_unavailable();
    }
    let any = |found: fn(&AccountStand) -> bool| lines.iter().any(|line| found(&line.stand));
    if any(|stand| matches!(stand, AccountStand::AtLimit { .. })) {
        let full = tf!(lang, "{name} has no room", "{name} sin margen", name = name);
        return match usage::margin_returns_at(provider, accounts, readings, now) {
            Some(back) => {
                let duration = wait(back.saturating_sub(now) as u64 / 1000);
                tf!(lang, "{full}, back in {duration}", "{full}, vuelve en {duration}", full = full, duration = duration)
            }
            None => full,
        };
    }
    if any(|stand| *stand == AccountStand::SignedOut) {
        tf!(lang, "{name} is signed out", "{name} sin sesión", name = name)
    } else if any(|stand| *stand == AccountStand::Disabled) {
        tf!(lang, "{name} is disabled", "{name} desactivado", name = name)
    } else {
        tf!(lang, "{name} is paid per use", "{name} de pago por uso", name = name)
    }
}

/// A wait of whole days says only the days.
fn wait(secs: u64) -> String {
    const DAY: u64 = 24 * 60 * 60;
    if secs >= DAY && secs % DAY < 60 * 60 { format!("{} d", secs / DAY) } else { super::text::short_duration(secs) }
}
