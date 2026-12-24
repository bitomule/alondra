// implements: task-flow
//! How Alondra signs what it says to a node: who sent it and when.

pub use alondra_engine_ports::outbox::{ALONDRA, author_of, stamped};

/// No session takes what was said: the node is not reachable.
#[derive(Debug, PartialEq, Eq)]
pub struct Unreachable;

#[cfg(test)]
mod tests {
    use super::*;

    /// A node with «no toques nada» from the orchestrator ignored a later «sube tu trabajo» from
    /// Claude: nothing said which instruction was newer or whose it was.
    #[test]
    fn every_message_to_a_node_says_who_sent_it_and_when() {
        let at = alondra_core::now_millis();
        let clock = crate::usage_pause::clock_text(at, at, false);
        assert_eq!(stamped("Claude, for Alice", at, "Push your work"), format!("[From Claude, for Alice · {clock}] Push your work"));
        assert_eq!(author_of("orchestrator"), "the orchestrator");
        assert_eq!(author_of("system"), ALONDRA);
        assert_eq!(author_of("user"), crate::domain_messages::user_name());
    }
}
