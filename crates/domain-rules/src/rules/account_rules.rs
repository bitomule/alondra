//! Accounts, their usage and distribution, models, and which account and model a task runs on.
use super::*;

pub(crate) fn record_accounts_command(domain: &mut DomainState, actor: &Actor, accounts: &Vec<alondra_core::accounts::AccountStatus>,
    reserve: &alondra_core::usage::Share, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    let mut seen = BTreeSet::new();
    if let Some(twice) = accounts.iter().find(|a| !seen.insert((a.provider, a.id.clone()))) {
        return fail("invalid_input", &format!("Account {} is recorded twice", twice.id));
    }
    if *reserve == alondra_core::usage::Share::NONE {
        return fail("invalid_input", "An account's reserve is above 0");
    }
    record_accounts(domain, accounts);
    domain.release_stale_sign_ins(lifecycles)?;
    domain.account_reserve = *reserve;
    domain.account_usage.retain(|usage| seen.contains(&(usage.provider, usage.account.clone())));
    Ok(())
}

pub(crate) fn record_account_policy_refused(domain: &mut DomainState, actor: &Actor, provider: &alondra_core::accounts::Provider,
    account: &alondra_core::accounts::AccountId) -> Result<()> {
    system(actor)?;
    let Some(status) = domain.accounts.iter_mut().find(|status| status.provider == *provider && status.id == *account) else {
        return fail("not_found", "The refused account is unknown");
    };
    if matches!(status.state, alondra_core::accounts::AccountState::SignedIn | alondra_core::accounts::AccountState::Unchecked) {
        status.state = alondra_core::accounts::AccountState::PolicyRefused;
    }
    Ok(())
}

pub(crate) fn record_session_worked(domain: &mut DomainState, actor: &Actor, account: &alondra_core::accounts::AccountKey, cards: &[InteractionId], lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.session_worked(account, cards, lifecycles)
}

pub(crate) fn record_distribution(domain: &mut DomainState, actor: &Actor, policy: &alondra_core::accounts::Policy, move_when_exhausted: &bool) -> Result<()> {
    system(actor)?;
    domain.account_policy = *policy;
    domain.account_moves = *move_when_exhausted;
    Ok(())
}

pub(crate) fn change_accounts_command(domain: &mut DomainState, actor: &Actor, provider: &alondra_core::accounts::Provider,
    change: &alondra_core::accounts::AccountChange) -> Result<()> {
    domain.accounts_guard(actor, *provider, change)?;
    change_accounts(domain, *provider, change);
    Ok(())
}

pub(crate) fn set_account_order(domain: &mut DomainState, actor: &Actor, order: &Vec<alondra_core::accounts::AccountKey>, expected_config_version: &String) -> Result<()> {
    domain.account_order_guard(actor, order, expected_config_version)?;
    domain.account_order.clone_from(order);
    Ok(())
}

pub(crate) fn replace_account_configuration_command(domain: &mut DomainState, actor: &Actor, accounts: &String, expected_config_version: &String) -> Result<()> {
    let accounts = alondra_core::options::OptionsFile::parse(accounts).map_err(|why| DomainError::new("invalid_input", why))?.accounts;
    replace_account_configuration(domain, actor, &accounts, expected_config_version)?;
    Ok(())
}

pub(crate) fn record_account_configuration(domain: &mut DomainState, actor: &Actor, order: &Vec<alondra_core::accounts::AccountKey>, version: &String) -> Result<()> {
    system(actor)?;
    domain.validate_account_order(order)?;
    nonempty(version)?;
    domain.account_order.clone_from(order);
    domain.account_config_version.clone_from(version);
    Ok(())
}

pub(crate) fn record_model_catalog(domain: &mut DomainState, actor: &Actor, catalog: &alondra_core::model_selection::AccountModelCatalog, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    nonempty(&catalog.revision)?;
    if !domain.accounts.iter().any(|account| account.provider == catalog.account.provider && account.id == catalog.account.account) {
        return fail("not_found", "The model catalog belongs to an unknown account");
    }
    if let Some(at) = domain.model_catalogs.iter().position(|known| known.account == catalog.account) {
        if domain.model_catalogs[at].measured_at > catalog.measured_at { return fail("stale_revision", "A newer model catalog is already recorded"); }
        let known = std::mem::replace(&mut domain.model_catalogs[at], catalog.clone());
        domain.retry_offered_again(&known, catalog, lifecycles)?;
    } else { domain.model_catalogs.push(catalog.clone()); }
    domain.model_catalogs.sort_by(|left, right| left.account.cmp(&right.account));
    Ok(())
}

pub(crate) fn request_task_selection(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, expected_selection: &String,
    selection: &alondra_core::model_selection::TaskSelection, pending: &alondra_core::model_selection::PendingTaskSelection, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.task_selection_guard(actor, task_id, expected_selection, selection, pending)?;
    let task = domain.tasks.get_mut(task_id).expect("checked above");
    task.selection = Some(selection.clone());
    task.pending_selection = Some(pending.clone());
    task.move_refused = None;
    domain.try_start_again(task_id, None, lifecycles)?;
    Ok(())
}

pub(crate) fn move_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, expected_selection: &String, account: &alondra_core::accounts::AccountKey,
    lifecycles: &mut Lifecycles) -> Result<()> {
    let (selection, pending) = domain.move_task_guard(actor, task_id, expected_selection, account)?;
    let task = domain.tasks.get_mut(task_id).expect("checked above");
    let rests = pending.is_none();
    task.selection = Some(selection);
    task.pending_selection = pending;
    task.move_refused = None;
    if rests {
        leave_hold_for_the_move(domain, task_id, account, lifecycles)?;
    }
    domain.try_start_again(task_id, None, lifecycles)?;
    Ok(())
}

pub(crate) fn record_task_selection(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, selection: &alondra_core::model_selection::TaskSelection,
    pending: &Option<alondra_core::model_selection::PendingTaskSelection>) -> Result<()> {
    system(actor)?;
    domain.not_ending(task_id)?;
    domain.active(task_id)?;
    if let Some(original) = &domain.task(task_id)?.selection
        && (selection.requested != original.requested
            || selection.requested_reasoning_effort != original.requested_reasoning_effort
            || selection.account != original.account
            || selection.account_pinned != original.account_pinned
            || selection.paid_account_grant != original.paid_account_grant
            || selection.allow_model_substitution != original.allow_model_substitution
            || selection.substitution_was_edited != original.substitution_was_edited)
    {
        return fail("invalid_input", "An execution cannot rewrite the user's model, account, reasoning effort or substitution permission");
    }
    if let Some(effective) = &selection.effective {
        let account = domain.task(task_id)?.account_key();
        if effective.model.provider != account.provider { return fail("invalid_input", "The effective model does not match the admitted provider"); }
        let clearing_unchanged = pending.is_none() && domain.task(task_id)?.pending_selection.is_some()
            && domain.task(task_id)?.selection.as_ref() == Some(selection);
        if !clearing_unchanged {
            let catalog = domain.model_catalogs.iter().find(|catalog| catalog.account == account)
                .ok_or_else(|| DomainError::new("model_catalog_unavailable", "Refresh the admitted account's model catalog before recording its effective model"))?;
            catalog.validate(effective).map_err(|why| DomainError::new("model_catalog_changed", why))?;
        }
    }
    if let (Some(account), Some(effective)) = (&selection.account, &selection.effective)
        && account.provider != effective.model.provider
    {
        return fail("invalid_input", "The effective model belongs to another provider than the selected account");
    }
    if let Some(pending) = pending {
        nonempty(&pending.reason)?;
        if pending.account.provider != pending.model.model.provider {
            return fail("invalid_input", "The pending model belongs to another provider");
        }
    }
    let task = domain.tasks.get_mut(task_id).expect("checked above");
    task.selection = Some(selection.clone());
    task.pending_selection = pending.clone();
    Ok(())
}

pub(crate) fn record_model_profiles(domain: &mut DomainState, actor: &Actor, profiles: &alondra_core::model_selection::ModelProfiles, version: &String) -> Result<()> {
    system(actor)?;
    nonempty(version)?;
    alondra_core::model_selection::validate_profiles(profiles).map_err(|why| DomainError::new("invalid_input", why))?;
    domain.model_profiles.clone_from(profiles);
    domain.model_profiles_version.clone_from(version);
    Ok(())
}

pub(crate) fn set_model_profile(domain: &mut DomainState, actor: &Actor, provider: &alondra_core::accounts::Provider,
    profile: &alondra_core::model_selection::ModelProfile, policy: &alondra_core::model_selection::RoleModelPolicy, expected_config_version: &String) -> Result<()> {
    domain.model_profile_guard(actor, *provider, *profile, policy, expected_config_version)?;
    domain.model_profiles.entry(*provider).or_default().insert(*profile, policy.clone());
    domain.model_profiles_version = alondra_core::model_selection::profiles_version(&domain.model_profiles);
    Ok(())
}

pub(crate) fn record_account_usage(domain: &mut DomainState, actor: &Actor, provider: &alondra_core::accounts::Provider, account: &alondra_core::accounts::AccountId,
    reading: &alondra_core::usage::UsageReading, at: &Millis, day: &String) -> Result<()> {
    system(actor)?;
    reading.check().map_err(|why| DomainError::new("invalid_input", why))?;
    if !alondra_core::usage::is_day(day) {
        return fail("invalid_input", "The day of a usage reading is YYYY-MM-DD");
    }
    let index = domain.account_usage.iter().position(|usage| usage.provider == *provider && usage.account == *account);
    let recorded = alondra_core::usage::record(index.map(|i| &domain.account_usage[i]), *provider, account, reading, *at, day);
    match index {
        Some(i) => domain.account_usage[i] = recorded,
        None => domain.account_usage.push(recorded),
    }
    Ok(())
}

pub(crate) fn defer_task_move(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, account: &alondra_core::accounts::AccountKey, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.active(task_id)?;
    if domain.task(task_id)?.pending_selection.as_ref().map(|pending| &pending.account) != Some(account) {
        return fail("conflict", "The task is not moving to that account");
    }
    if domain.lifecycle(lifecycles, task_id)?.execution().is_some() {
        domain.leave_for_the_move(task_id, lifecycles)?;
    }
    end_gate_pause(domain, task_id, lifecycles)?;
    leave_hold_for_the_move(domain, task_id, account, lifecycles)?;
    domain.tasks.get_mut(task_id).expect("checked above").pending_selection = None;
    Ok(())
}

pub(crate) fn abort_task_selection(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, selection: &Option<alondra_core::model_selection::TaskSelection>,
    refused: &Option<alondra_core::model_selection::MoveRefused>) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    if let Some(refused) = refused { nonempty(&refused.reason)?; }
    let task = domain.tasks.get_mut(task_id).expect("checked above");
    task.selection = selection.clone();
    task.pending_selection = None;
    task.fresh_session = None;
    if refused.is_some() { task.move_refused = refused.clone(); }
    Ok(())
}

pub(crate) fn probe_claude_access(domain: &mut DomainState, actor: &Actor, provider: &alondra_core::accounts::Provider, hold: &ProviderHold,
    account: &Option<alondra_core::accounts::AccountId>, pool: &Option<alondra_core::usage::WindowKind>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    if *hold == ProviderHold::SignedOut {
        return fail("invalid_input", "Only the user's answer probes Claude's sign-in");
    }
    if probe_provider(domain, *provider, *hold, account.as_ref(), pool.as_ref(), lifecycles)?.is_none() {
        return fail("not_found", "No task waits for Claude");
    }
    Ok(())
}
