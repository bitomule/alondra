// implements: spec-summaries
//! Alondra's cards about a change to the specs or a lasting decision. Their body is the author's
//! plain summary, so the card draws no spec file: the map holds those for a client that draws it.
use alondra_domain_model::spec_card::SpecCard;
use alondra_domain_model::{Author, Interaction, SystemCard};

/// Alondra's card of a change to the specs or of a lasting decision, if the card is one.
pub(super) fn change_card(interaction: &Interaction) -> Option<SpecCard> {
    (interaction.author == Author::System && matches!(interaction.system_card, Some(SystemCard::SpecChange)))
        .then(|| SpecCard::from_body(&interaction.body))
        .flatten()
}
