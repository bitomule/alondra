//! What the over-pace card quotes: each account's own figures, as the usage gauge shows them.
//! The card's body holds them, so every client words them in its own language.
// implements: usage-hold

use serde::{Deserialize, Serialize};

use super::{AccountLine, AccountStand, PlanLimit};
use crate::model::Millis;
use crate::text::{Lang, t, tf};

/// A moment on the Mac's calendar, written once: the card stays as it was raised, so it names a
/// date and never «tomorrow».
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalMoment {
    /// From 1 to 12.
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PaceAccount {
    pub name: String,
    pub stand: PaceStand,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PaceStand {
    /// In whole percentages.
    SpentShare { today_spent: u32, today_share: u32, week_left: u32 },
    AtLimit {
        #[serde(default)]
        limit: Option<PlanLimit>,
        #[serde(default)]
        back: Option<LocalMoment>,
    },
    SignedOut,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PaceCard {
    pub accounts: Vec<PaceAccount>,
}

impl PaceCard {
    /// The accounts that spent today's share first, so a long list never leaves them out, then the
    /// ones that cannot work. One that is off or paid per use limits nothing and is not named.
    pub fn of(lines: &[AccountLine], now: Millis, local: impl Fn(Millis) -> LocalMoment) -> Self {
        let whole = |percent: f64| percent.round().max(0.0) as u32;
        let spent = lines.iter().filter(|line| line.stand == AccountStand::CanWork).filter_map(|line| {
            let ((today_spent, today_share), week) = line.spent_todays_share().zip(line.week_percent)?;
            Some((line, PaceStand::SpentShare { today_spent: whole(today_spent), today_share: whole(today_share), week_left: whole(100.0 - week) }))
        });
        let stopped = lines.iter().filter_map(|line| match line.stand {
            AccountStand::AtLimit { until } => Some((line, PaceStand::AtLimit { limit: line.limit, back: until.filter(|until| *until > now).map(&local) })),
            AccountStand::SignedOut => Some((line, PaceStand::SignedOut)),
            AccountStand::CanWork | AccountStand::Disabled | AccountStand::PayPerUse => None,
        });
        Self { accounts: spent.chain(stopped).map(|(line, stand)| PaceAccount { name: line.name.clone(), stand }).collect() }
    }

    pub fn to_body(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_body(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }

    /// One part per account, in at most `max` characters: when they do not fit, only how many
    /// there are, and [`Self::detail`] names them.
    pub fn why(&self, lang: Lang, max: usize) -> String {
        let joined = self.parts(lang).join(" · ");
        if joined.chars().count() <= max {
            return joined;
        }
        tf!(lang, "{count} accounts are over their share or stopped", "{count} cuentas pasan de su parte o están paradas", count = self.accounts.len())
    }

    /// Every account, when the card's face could not name them.
    pub fn detail(&self, lang: Lang, max: usize) -> Option<String> {
        let parts = self.parts(lang);
        (parts.join(" · ").chars().count() > max).then(|| parts.iter().map(|part| format!("- {part}")).collect::<Vec<_>>().join("\n"))
    }

    fn parts(&self, lang: Lang) -> Vec<String> {
        self.accounts.iter().map(|account| account.text(lang)).collect()
    }
}

impl PaceAccount {
    fn text(&self, lang: Lang) -> String {
        let name = &self.name;
        match &self.stand {
            PaceStand::SpentShare { today_spent, today_share, week_left } => tf!(lang,
                "{name}: {spent}% of the week spent today, its share was {share}%, {left}% left",
                "{name}: hoy gastó el {spent} % de la semana y su parte era el {share} %, le queda el {left} %",
                name = name, spent = today_spent, share = today_share, left = week_left),
            PaceStand::AtLimit { limit, back } => {
                let held = match limit {
                    Some(PlanLimit::Week) => t!(lang, "at its weekly limit", "en su límite semanal"),
                    Some(PlanLimit::FiveHour) => t!(lang, "at its 5-hour limit", "en su límite de 5 h"),
                    None => t!(lang, "at its limit", "en su límite"),
                };
                match back {
                    Some(back) => tf!(lang, "{name}: {held}, back {at}", "{name}: {held}, vuelve el {at}", name = name, held = held, at = back.text(lang)),
                    None => format!("{name}: {held}"),
                }
            }
            PaceStand::SignedOut => tf!(lang, "{name}: signed out", "{name}: sin sesión", name = name),
        }
    }
}

const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];

impl LocalMoment {
    fn text(self, lang: Lang) -> String {
        let index = usize::from(self.month.clamp(1, 12)) - 1;
        let time = format!("{:02}:{:02}", self.hour, self.minute);
        match lang {
            Lang::En => format!("{} {} at {time}", MONTHS_EN[index], self.day),
            Lang::Es => format!("{} {} a las {time}", self.day, MONTHS_ES[index]),
        }
    }
}
