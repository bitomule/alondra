//! A node whose turn a Claude API error ended (Claude Code's `StopFailure` hook) never waits in
//! nobody's hands. A transient error pauses it in the gate, which sends it back to its task once
//! the retry is due (`alondra_domain_model::after_api_failure`); the usage limit waits for its
//! reset; while the API looks down for every node they all wait, one of them probing it, with no
//! card. A card asks the user only when trying again cannot help, or when the API answers other
//! nodes and this one still fails after every retry. The hook itself cannot make Claude go on
//! (code.claude.com/docs/en/hooks), so going on is always a message to the node.
pub use alondra_engine_ports::api::{ApiWatch, outage_probe, resume_text};
