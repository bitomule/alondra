// implements: spec-summaries
//! The plain summary an author writes with a change to approved specs, a lasting decision or a
//! final result: what changes for a person, why, and the blocks that show it. Alondra checks its shape and limits and
//! never reads its words; the cards draw it.
use crate::specs::{path_problem, StoredImage};
use alondra_core::text::{t, Lang};
use serde::{Deserialize, Serialize};

pub const HEADLINE_MAX: usize = 120;
pub const WHY_MAX: usize = 400;
pub const TECHNICAL_MAX: usize = 160;
pub const BLOCKS_MAX: usize = 6;
pub const ROWS_MAX: usize = 8;
pub const COLUMNS_MIN: usize = 2;
pub const COLUMNS_MAX: usize = 4;
pub const TABLE_ROWS_MAX: usize = 12;
pub const TEXT_MAX: usize = 600;
pub const MERMAID_MAX: usize = 4000;
const ALT_MAX: usize = 120;

/// The kinds of Mermaid diagram every client draws.
pub const MERMAID_KINDS: [&str; 6] = ["flowchart", "graph", "sequenceDiagram", "stateDiagram", "stateDiagram-v2", "classDiagram"];

/// What a person reads of a change: one line of what changes, why, and between one and six blocks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecSummary {
    pub headline: String,
    pub why: String,
    /// What is only technical, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub technical: Option<String>,
    /// The language the author wrote it in.
    pub language: alondra_foundation::Lang,
    pub blocks: Vec<SummaryBlock>,
}

impl SpecSummary {
    /// The smallest summary that keeps its limits: one line, said again as its only block.
    pub fn plain(line: &str) -> Self {
        Self { headline: line.to_owned(), why: line.to_owned(), technical: None, language: alondra_foundation::Lang::En, blocks: vec![SummaryBlock::Text { text: line.to_owned() }] }
    }
}

/// One case of a before and after block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeforeAfterRow {
    pub case: String,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SummaryBlock {
    BeforeAfter { rows: Vec<BeforeAfterRow> },
    Table { columns: Vec<String>, rows: Vec<Vec<String>> },
    Mermaid { mermaid: String },
    /// A PNG or JPEG of the task's worktree, of at most 2 MB; `image` is Alondra's copy of it.
    Image {
        source: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image: Option<StoredImage>,
    },
    Text { text: String },
}

/// Where a summary leaves its limits: the field, as the author named it, and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryProblem {
    pub field: String,
    pub message: String,
}

fn problem(field: impl Into<String>, message: impl Into<String>) -> Result<(), SummaryProblem> {
    Err(SummaryProblem { field: field.into(), message: message.into() })
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

fn one_line(text: &str) -> bool {
    !text.contains(['\n', '\r'])
}

impl SpecSummary {
    /// Whether the summary keeps its limits; the first one it breaks, never what its words say.
    pub fn check(&self) -> Result<(), SummaryProblem> {
        let headline = self.headline.trim();
        if headline.is_empty() || chars(headline) > HEADLINE_MAX || !one_line(headline) {
            return problem("summary.headline", format!("The headline is one non-empty line of at most {HEADLINE_MAX} characters"));
        }
        let why = self.why.trim();
        if why.is_empty() || chars(why) > WHY_MAX {
            return problem("summary.why", format!("The why has from 1 to {WHY_MAX} characters"));
        }
        if let Some(technical) = &self.technical
            && (chars(technical.trim()) > TECHNICAL_MAX || !one_line(technical.trim()))
        {
            return problem("summary.technical", format!("The technical note is one line of at most {TECHNICAL_MAX} characters"));
        }
        if self.blocks.is_empty() || self.blocks.len() > BLOCKS_MAX {
            return problem("summary.blocks", format!("A summary has from 1 to {BLOCKS_MAX} blocks"));
        }
        self.blocks.iter().enumerate().try_for_each(|(index, block)| block.check(&format!("summary.blocks[{index}]")))
    }

    /// What tells the author's own reading of the specs from what Alondra reads in them.
    pub fn origin(lang: Lang) -> &'static str {
        t!(lang, "The agent's explanation, not taken from the specs", "Explicación del agente, no sale de las specs")
    }

    /// The whole summary as it opens a card: its headline, then its body.
    pub fn opening(&self, lang: Lang) -> String {
        format!("**{}**\n\n{}", self.headline.trim(), self.markdown(lang))
    }

    /// The opening of a card or a map about specs, under the line that says whose words it holds.
    pub fn explained(&self, lang: Lang) -> String {
        format!("*{}*\n\n{}", Self::origin(lang), self.opening(lang))
    }

    /// The summary as a card body: its blocks, then why, then the technical note in one line.
    pub fn markdown(&self, lang: Lang) -> String {
        let mut parts: Vec<String> = self.blocks.iter().map(|block| block.markdown(lang)).collect();
        parts.push(format!("**{}**\n\n{}", t!(lang, "Why", "Por qué"), self.why.trim()));
        if let Some(technical) = self.technical.as_deref().map(str::trim).filter(|note| !note.is_empty()) {
            parts.push(format!("{} {technical}", t!(lang, "Technical note:", "Nota técnica:")));
        }
        parts.join("\n\n")
    }
}

impl SummaryBlock {
    fn check(&self, at: &str) -> Result<(), SummaryProblem> {
        match self {
            Self::BeforeAfter { rows } if rows.is_empty() || rows.len() > ROWS_MAX => {
                problem(format!("{at}.rows"), format!("A before and after block has from 1 to {ROWS_MAX} rows"))
            }
            Self::BeforeAfter { .. } => Ok(()),
            Self::Table { columns, .. } if !(COLUMNS_MIN..=COLUMNS_MAX).contains(&columns.len()) => {
                problem(format!("{at}.columns"), format!("A table has from {COLUMNS_MIN} to {COLUMNS_MAX} columns"))
            }
            Self::Table { rows, .. } if rows.is_empty() || rows.len() > TABLE_ROWS_MAX => {
                problem(format!("{at}.rows"), format!("A table has from 1 to {TABLE_ROWS_MAX} rows"))
            }
            Self::Table { columns, rows } => match rows.iter().position(|row| row.len() != columns.len()) {
                Some(row) => problem(format!("{at}.rows[{row}]"), "Every row of a table has one cell per column"),
                None => Ok(()),
            },
            Self::Mermaid { mermaid } => {
                let kind = mermaid.split_whitespace().next().unwrap_or_default();
                if mermaid.trim().is_empty() || chars(mermaid) > MERMAID_MAX || !MERMAID_KINDS.contains(&kind) {
                    return problem(format!("{at}.mermaid"), format!("A diagram has at most {MERMAID_MAX} characters and is one of: {}", MERMAID_KINDS.join(", ")));
                }
                Ok(())
            }
            Self::Image { source, image, .. } => match (path_problem(source), image) {
                (Some(why), _) => problem(format!("{at}.source"), why),
                (None, None) => problem(format!("{at}.source"), "Alondra keeps no copy of this image"),
                (None, Some(_)) => Ok(()),
            },
            Self::Text { text } if text.trim().is_empty() || chars(text) > TEXT_MAX => {
                problem(format!("{at}.text"), format!("A text block has from 1 to {TEXT_MAX} characters"))
            }
            Self::Text { .. } => Ok(()),
        }
    }

    fn markdown(&self, lang: Lang) -> String {
        match self {
            Self::BeforeAfter { rows } => table(
                &[t!(lang, "Case", "Caso"), t!(lang, "Before", "Antes"), t!(lang, "After", "Después")],
                rows.iter().map(|row| vec![row.case.as_str(), row.before.as_str(), row.after.as_str()]),
            ),
            Self::Table { columns, rows } => table(&columns.iter().map(String::as_str).collect::<Vec<_>>(), rows.iter().map(|row| row.iter().map(String::as_str).collect())),
            Self::Mermaid { mermaid } => {
                let fence = "`".repeat(mermaid.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1);
                format!("{fence}mermaid\n{}\n{fence}", mermaid.trim_end())
            }
            Self::Image { image: Some(image), alt, .. } => {
                let alt: String = alt.as_deref().unwrap_or_default().chars().take(ALT_MAX).filter(|c| !matches!(c, '[' | ']' | '\n' | '\r')).collect();
                format!("![{alt}]({})", image.route())
            }
            Self::Image { image: None, .. } => String::new(),
            Self::Text { text } => text.trim().to_owned(),
        }
    }
}

fn cell(text: &str) -> String {
    text.trim().replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn table<'a>(header: &[&str], rows: impl Iterator<Item = Vec<&'a str>>) -> String {
    let line = |cells: Vec<String>| format!("| {} |", cells.join(" | "));
    let mut lines = vec![line(header.iter().map(|text| cell(text)).collect()), line(header.iter().map(|_| "---".to_owned()).collect())];
    lines.extend(rows.map(|row| line(row.into_iter().map(cell).collect())));
    lines.join("\n")
}
