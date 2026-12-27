//! The judgments only the user can give. A validator asks for one with a card Alondra writes: the
//! rule as Probata reads it, its evidence on the commit the round validates, and whether it holds.
//! What the user presses is the record of that validation, at the fingerprint of what the card
//! showed; what the user only writes records nothing.

use crate::validation::{DeliveredCapture, RoundState, TaskValidation, ValidationKind, ValidationRound, ValidationVerdict};
use crate::{clip, CardKind, CardSpec, ContentKind, DomainState, Interaction, InteractionId, QuestionOption, Scope};
use alondra_core::text::{t, Lang};
use serde::{Deserialize, Serialize};

pub const HOLDS: &str = "holds";
pub const DOES_NOT_HOLD: &str = "does_not_hold";
/// The cards a task remembers having asked the user to judge.
const MAX_JUDGMENT_CARDS: usize = 64;

/// A rule and its evidence as a card shows them, read by Alondra from the commit of the round.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgedRule {
    /// `<component>/<rule> [<method>]`.
    pub subject: String,
    /// The fingerprint of what is shown.
    pub inputs: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    /// What the rule asks the judge to look at, when it says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub criteria: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<DeliveredCapture>,
}

/// A card that asked the user for a judgment, and what its answer was worth.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedJudgment {
    pub card: InteractionId,
    pub subject: String,
    pub inputs: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered: Option<JudgmentAnswer>,
    /// The commit the card showed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub commit: String,
    /// The user's judgment while Probata's ledger does not hold it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owed: Option<OwedJudgment>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwedJudgment {
    pub met: bool,
    pub reasoning: String,
    /// Why the node was last told the ledger does not hold it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unwritten: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgmentAnswer {
    Met,
    Unmet,
    /// What the card showed is not what the task validates now: nothing was recorded.
    Outdated,
}

/// The verdict of the option the user pressed.
pub fn verdict(option: &str) -> Option<ValidationVerdict> {
    match option {
        HOLDS => Some(ValidationVerdict::Met),
        DOES_NOT_HOLD => Some(ValidationVerdict::Unmet),
        _ => None,
    }
}

impl JudgedRule {
    pub fn options(lang: Lang) -> Vec<QuestionOption> {
        [(HOLDS, t!(lang, "It holds", "Se cumple")), (DOES_NOT_HOLD, t!(lang, "It does not hold", "No se cumple"))]
            .map(|(id, label)| QuestionOption { id: id.into(), label: label.into(), description: None }).into()
    }

    /// The card that asks for the judgment, in `lang`; `why` is the validator's own words.
    pub fn card(&self, why: &str, lang: Lang) -> CardSpec {
        let why = match why.trim() {
            "" => t!(lang, "Only a person can say whether this rule holds, and the delivery waits for it.", "Solo una persona puede decir si esta regla se cumple, y la entrega espera a que lo digas."),
            why => why,
        };
        CardSpec { language: Some(lang), ..CardSpec::new(CardKind::Decide, clip(self.title.trim(), CardSpec::TITLE_MAX)) }
            .needing(t!(lang, "Say whether this rule holds", "Di si esta regla se cumple"))
            .why(clip(why, CardSpec::WHY_MAX))
            .content(ContentKind::Report, self.shown(lang))
    }

    fn shown(&self, lang: Lang) -> String {
        let mut out = vec![];
        if !self.steps.is_empty() {
            out.push(self.steps.iter().map(|step| format!("· {step}")).collect::<Vec<_>>().join("\\\n"));
        }
        if let Some(criteria) = &self.criteria {
            out.push(format!("**{}**\n\n{}", t!(lang, "What to look at", "En qué fijarse"), criteria.trim()));
        }
        for file in &self.evidence {
            out.push(match &file.image {
                Some(image) => format!("`{path}`\n\n![{path}]({})", image.route(), path = file.path),
                None => format!("`{}` ({})", file.path, t!(lang, "not a PNG or JPEG: it cannot be shown here", "no es PNG ni JPEG: no se puede mostrar aquí")),
            });
        }
        if out.is_empty() {
            out.push(format!("`{}`", self.subject));
        }
        out.join("\n\n")
    }
}

impl ValidationRound {
    /// Whether the round still waits for the user to judge `subject`.
    pub fn awaits_person(&self, subject: &str) -> bool {
        self.owed().any(|item| item.kind == ValidationKind::Person && item.subject == subject)
    }

    /// Whether the round lists `subject` at `inputs` and an answer about it still counts.
    pub fn takes_judgment(&self, subject: &str, inputs: &str) -> bool {
        matches!(self.state, RoundState::Requested | RoundState::Validating | RoundState::Interrupted)
            && self.lists_judgment(subject, inputs)
    }

    /// Whether the round lists `subject` for a person at `inputs`.
    pub fn lists_judgment(&self, subject: &str, inputs: &str) -> bool {
        self.items.iter().any(|item| item.kind == ValidationKind::Person && item.subject == subject && item.inputs == inputs)
    }
}

impl TaskValidation {
    /// Whether Probata reads the specs of what the task validates: its results are shared outside
    /// every branch, so nothing is committed after validating.
    pub fn by_probata(&self) -> bool {
        self.readings.iter().any(|reading| reading.shared_ledger.is_some())
            || self.rounds.iter().flat_map(|round| &round.items).any(|item| matches!(item.kind, ValidationKind::Check | ValidationKind::Composition | ValidationKind::Person))
    }

    pub fn push_judgment_card(&mut self, asked: AskedJudgment) {
        self.judgment_cards.push(asked);
        let over = self.judgment_cards.len().saturating_sub(MAX_JUDGMENT_CARDS);
        self.judgment_cards.drain(..over);
    }

    pub fn judgment_card(&self, card: &InteractionId) -> Option<&AskedJudgment> {
        self.judgment_cards.iter().find(|asked| asked.card == *card)
    }

    /// The judgments the user gave that the ledger does not hold yet.
    pub fn owed_judgments(&self) -> impl Iterator<Item = &AskedJudgment> {
        self.judgment_cards.iter().filter(|asked| asked.owed.is_some())
    }
}

impl DomainState {
    /// What the agent is told after the user's answer to a card that asked for a judgment: what it
    /// recorded. None for any other card.
    pub fn judgment_told(&self, interaction: &Interaction) -> Option<String> {
        let Scope::Task { task_id } = &interaction.scope else { return None };
        let asked = self.tasks.get(task_id)?.validation.judgment_card(&interaction.id)?;
        let subject = &asked.subject;
        let verdict = match asked.answered {
            Some(JudgmentAnswer::Met) => ValidationVerdict::Met,
            Some(JudgmentAnswer::Unmet) => ValidationVerdict::Unmet,
            Some(JudgmentAnswer::Outdated) => return Some(format!(
                "That answer was about an earlier version of {subject}, which is not what your task validates now: nothing was recorded. \
                 If your round still lists it, ask again with ask and judges \"{subject}\".")),
            None => return Some(format!(
                "The user pressed neither option, so {subject} is still pending: answer what they wrote, then ask again with ask and judges \"{subject}\".")),
        };
        Some(format!(
            "Alondra recorded {subject} as {} in your round, judged by the user, and writes it to the ledger itself: there is nothing for you to do for it.",
            verdict.as_str()))
    }
}
