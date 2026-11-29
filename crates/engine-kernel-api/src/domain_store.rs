//! The journal the runtime speaks to, through the engine's port.
pub use alondra_engine_ports::journal::*;
pub use alondra_engine_ports::journal::{Journal, JournalFiles, OwnerJournal, ReadTransaction};
pub use alondra_engine_ports::journal::account_move::{AccountMove, Plan as AccountMovePlan, Step as AccountMoveStep};
pub use alondra_engine_ports::journal::handover::{Handover, Plan as HandoverPlan, Process as HandoverProcess, Step as HandoverStep, copy_path as handover_copy_path};
pub use alondra_engine_ports::journal::owner::{
    AdapterRefusal, Adoption, DiscardReason, ObservationRefusal, OwnerCommit, OwnerDraft, Preparer, Refuse, StagedOutcome, carried_refusal, refuse_next,
};
pub use alondra_engine_ports::journal::provider_transition;

/// What the journal records of the orchestrator's batches.
pub mod batch_effects {
    pub use alondra_engine_ports::journal::batch::*;
}
pub mod model_metrics {
    pub use alondra_engine_ports::journal::metrics::{Decision, DecisionKind};
}
pub mod metrics_fold {
    pub use alondra_engine_ports::journal::metrics::Spent;
}
pub mod wording {
    pub use alondra_domain_model::orchestrator_wording::{approved_plan_work, orchestrator_text};
    pub use alondra_engine_ports::journal::decisions::{SdkDecision, SdkDecisions};
}
pub mod provider_settings {
    pub use alondra_daemon_engine_model::options::{pending, read_optional, read_options};
    pub use alondra_engine_ports::journal::settings::{PendingProjection, ProjectionIdentity};
}
