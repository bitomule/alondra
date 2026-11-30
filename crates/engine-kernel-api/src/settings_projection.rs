use crate::domain_store::provider_settings::{PendingProjection, ProjectionIdentity, read_optional};
use alondra_daemon_engine_model::options::{prepare_pending, replace};
use crate::domain_store::{Attached, StoreError};
use crate::Runtime;
use crate::locks::Poisonable as _;
use alondra_domain_model::{Actor, Command, CommandEnvelope, DomainError, PROTOCOL_VERSION};
use anyhow::Result;
use std::path::Path;

pub fn recover(domain: &dyn Runtime, home: &Path) -> Result<()> {
    domain.store().lock_or_exit("the domain store").recover_settings(home)
}

pub fn apply(domain: &dyn Runtime, home: &Path, actor: &Actor, command: CommandEnvelope, previous: Option<String>, target: String, recorded: Vec<Command>) -> Result<(), StoreError> {
    apply_authorized(domain, home, actor, command, previous, target, recorded, || Ok(()), |_| Ok(()))
}

#[allow(clippy::too_many_arguments)]
pub fn apply_authorized(domain: &dyn Runtime, home: &Path, actor: &Actor, command: CommandEnvelope, previous: Option<String>, target: String, recorded: Vec<Command>,
    authorize: impl Fn() -> anyhow::Result<()>, prepare_accounts: impl FnOnce(&alondra_domain_model::DomainState) -> Result<(), StoreError>) -> Result<(), StoreError>
{
    recover(domain, home)?;
    let identity = ProjectionIdentity::new(actor, &command, previous.as_deref(), &target)?;
    let scope = alondra_store::AuthorityScope::new(command.data_epoch.clone())?;
    let projection = PendingProjection { identity: identity.clone(), previous, target };
    let result = domain.own_projected(scope, |transaction| {
        authorize().map_err(|_| DomainError::new("forbidden", "Device approval was revoked before the settings change"))?;
        transaction.stage_command(actor, &command, Attached::None)?;
        for (index, recorded) in recorded.into_iter().enumerate() {
            let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: command.data_epoch.clone(),
                command_id: format!("{}-projection-{index}", command.command_id).into(), expected_revision: 0, command: recorded };
            transaction.stage_command(&Actor::System, &envelope, Attached::None)?;
        }
        if read_optional(&alondra_core::options::path_in(home))? != projection.previous {
            return Err(DomainError::new("stale_config", "The options file changed; refresh Settings before saving").into());
        }
        transaction.record_settings_projection(&projection.identity)?;
        prepare_pending(home, &serde_json::to_vec(&projection)?)?;
        prepare_accounts(transaction.domain_state())?;
        if read_optional(&alondra_core::options::path_in(home))? != projection.previous {
            return Err(DomainError::new("stale_config", "The options file changed during account preparation; preserve the external edit and reconcile Settings").into());
        }
        replace(&alondra_core::options::path_in(home), projection.target.as_bytes())?;
        Ok(())
    }, |store| store.recover_settings(home));
    match result {
        Ok(_) => Ok(()),
        Err(why) => {
            let was_committed = { let store = domain.store().lock_or_exit("the domain store"); store.settings_committed(&identity)? };
            recover(domain, home)?;
            if was_committed { Ok(()) } else { Err(why) }
        }
    }
}
