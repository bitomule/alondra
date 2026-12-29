use crate::{AuthorityScope, Error, Result, check_epoch, codec};
use alondra_domain::{Event, InputId, Owner, TaskLifecycle};
use alondra_foundation::InteractionId;
use alondra_foundation::{Revision, TaskId};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;

pub(super) fn load(
    connection: &Connection,
    scope: &AuthorityScope,
    task: &TaskId,
    known: &mut KnownInputs,
) -> Result<(TaskLifecycle, InputId)> {
    let (initial, revision) = head(connection, scope, task)?;
    crate::measure::aggregate_loaded();
    let initial = InputId::new(initial)?;
    let (aggregate, _) = replay(connection, task, initial.clone(), revision, known, |_, _| Ok::<_, Error>(()))?;
    Ok((aggregate, initial))
}

/// The aggregate a task's stored events rebuild, checked as `load` checks it, and what `read`
/// made of each event from the aggregate it applies to.
pub(super) fn replay<T, E: From<Error>>(
    connection: &Connection,
    task: &TaskId,
    initial: InputId,
    revision: Revision,
    known: &mut KnownInputs,
    mut read: impl FnMut(&TaskLifecycle, &Event) -> std::result::Result<T, E>,
) -> std::result::Result<(TaskLifecycle, Vec<T>), E> {
    let base = crate::history_summary::base(connection, task)?.map(|(lifecycle, _)| lifecycle);
    let mut replay = Replay::start(connection, task.clone(), initial, base, std::mem::take(known))?;
    let mut statement = connection
        .prepare_cached("SELECT revision,event FROM lifecycle_events WHERE task_id=?1 ORDER BY revision")
        .map_err(Error::from)?;
    let rows = statement
        .query_map(params![task.0], |row| Ok((crate::read_number(row, 0)?, row.get::<_, String>(1)?)))
        .map_err(Error::from)?;
    for row in rows {
        let (next, encoded) = row.map_err(Error::from)?;
        replay.step(connection, next, &encoded, &mut read)?;
    }
    let (aggregate, entries, inputs) = replay.finish(connection, revision)?;
    *known = inputs;
    Ok((aggregate, entries))
}

/// One task's replay, fed its events in revision order by whoever reads them.
pub(super) struct Replay<T> {
    aggregate: TaskLifecycle,
    entries: Vec<T>,
    known: KnownInputs,
}

impl<T> Replay<T> {
    /// A replay from `base`, the lifecycle a summary of the task's earlier events keeps, or from
    /// the planned task when it has none.
    pub(super) fn start(connection: &Connection, task: TaskId, initial: InputId, base: Option<TaskLifecycle>, mut known: KnownInputs) -> Result<Self> {
        let aggregate = match base {
            Some(base) if *base.task() == task => base,
            Some(_) => return Err(Error::journal(&task, 0, None, "SummaryTask", None)),
            None => TaskLifecycle::planned(task, initial)?,
        };
        known.require(connection, &aggregate)?;
        Ok(Self { aggregate, entries: vec![], known })
    }

    pub(super) fn step<E: From<Error>>(
        &mut self,
        connection: &Connection,
        next: Revision,
        encoded: &str,
        read: &mut impl FnMut(&TaskLifecycle, &Event) -> std::result::Result<T, E>,
    ) -> std::result::Result<(), E> {
        let task = self.aggregate.task();
        if encoded.len() > crate::MAX_PAYLOAD {
            return Err(Error::journal(task, next, None, "EventCapacity", None).into());
        }
        let event: codec::EventRecord = serde_json::from_str(encoded)
            .map_err(|_| Error::journal(task, next, None, "EventEncoding", None))?;
        let event_name = Some(event.event_name());
        if next != self.aggregate.revision() + 1 {
            return Err(Error::journal(task, next, event_name, "RevisionSequence", None).into());
        }
        crate::measure::event_decoded();
        let event = event.decode(&self.aggregate).map_err(|error| {
            let refusal = match error { Error::Domain(refusal) => Some(refusal), _ => None };
            Error::journal(task, next, event_name, "EventDecode", refusal)
        })?;
        let named: Vec<InputId> = event.inputs().into_iter().cloned().collect();
        let advanced = self.aggregate
            .advanced(self.aggregate.revision(), event.clone())
            .map_err(|refusal| Error::journal(task, next, event_name, "Apply", Some(refusal)))?;
        self.entries.push(read(&self.aggregate, &event)
            .map_err(|_| Error::journal(task, next, event_name, "EventProjection", None))?);
        self.aggregate = advanced;
        self.known.require_named(connection, &self.aggregate, &named)?;
        Ok(())
    }

    /// Lets go of what was read of the events so far, once each has been checked.
    pub(super) fn forget_entries(&mut self) {
        self.entries.clear();
    }

    pub(super) fn revision(&self) -> Revision {
        self.aggregate.revision()
    }

    pub(super) fn finish(self, connection: &Connection, revision: Revision) -> Result<(TaskLifecycle, Vec<T>, KnownInputs)> {
        if self.aggregate.revision() != revision {
            return Err(Error::journal(self.aggregate.task(), revision, None, "JournalHead", None));
        }
        verify_relations(connection, &self.aggregate)?;
        Ok((self.aggregate, self.entries, self.known))
    }
}

/// The checks a replay ends with, for an aggregate already replayed from `initial`. Counting its
/// events reads its whole history, so it is asked for only when one may have gone away; the last
/// one is always looked at.
pub(super) fn revalidate(
    connection: &Connection,
    scope: &AuthorityScope,
    aggregate: &TaskLifecycle,
    initial: &InputId,
    known: &mut KnownInputs,
    count_events: bool,
) -> Result<()> {
    let (stored, revision) = head(connection, scope, aggregate.task())?;
    if stored != initial.as_str() {
        return Err(Error::journal(aggregate.task(), aggregate.revision(), None, "InitialInput", None));
    }
    let summarized: Revision = connection
        .prepare_cached("SELECT coalesce(max(revision),0) FROM lifecycle_summaries WHERE task_id=?1")?
        .query_row(params![aggregate.task().0], |row| crate::read_number(row, 0))?;
    let last: Revision = connection
        .prepare_cached("SELECT coalesce(max(revision),?2) FROM lifecycle_events WHERE task_id=?1")?
        .query_row(params![aggregate.task().0, crate::sql_number(summarized)?], |row| crate::read_number(row, 0))?;
    if aggregate.revision() != revision || revision < summarized || last != revision
        || (count_events && events(connection, aggregate.task())? != revision - summarized)
    {
        return Err(Error::journal(aggregate.task(), aggregate.revision(), None, "JournalHead", None));
    }
    known.require(connection, aggregate)?;
    verify_relations(connection, aggregate)
}

fn events(connection: &Connection, task: &TaskId) -> Result<u64> {
    crate::measure::history_counted();
    Ok(connection
        .prepare_cached("SELECT count(*) FROM lifecycle_events WHERE task_id=?1")?
        .query_row(params![task.0], |row| crate::read_number(row, 0))?)
}

fn head(connection: &Connection, scope: &AuthorityScope, task: &TaskId) -> Result<(String, Revision)> {
    check_epoch(connection, scope)?;
    let row: Option<(String, String, Revision)> = connection
        .query_row(
            "SELECT epoch,initial_input,revision FROM lifecycle_tasks WHERE task_id=?1",
            params![task.0],
            |row| Ok((row.get(0)?, row.get(1)?, crate::read_number(row, 2)?)),
        )
        .optional()?;
    let (epoch, initial, revision) = row.ok_or(Error::MissingTask)?;
    if epoch != scope.epoch.0 {
        return Err(Error::WrongScope);
    }
    Ok((initial, revision))
}

/// The inputs of one task already found stored, or written by the transaction that keeps them.
/// Its inputs never change once written, so a replay or a transaction looks each one up once
/// however many events it stays pending for, and after each event a replay only looks at the
/// inputs that event names: no other can have become pending.
#[derive(Default)]
pub(super) struct KnownInputs {
    stored: BTreeSet<InputId>,
    /// The revision of the aggregate whose pending inputs were all found stored.
    found_at: Option<Revision>,
}

impl KnownInputs {
    pub(super) fn stored(&mut self, input: &InputId) {
        self.stored.insert(input.clone());
    }
    /// What the next transaction starts from: that the pending inputs of `aggregate` were all found
    /// stored, without their names, which would stay in memory after the task ends.
    pub(super) fn handed_on(&self, aggregate: &TaskLifecycle) -> Option<Self> {
        (self.found_at == Some(aggregate.revision())).then(|| Self { stored: BTreeSet::new(), found_at: self.found_at })
    }
    /// The same as [`Self::require`] right after an event that names `named`: of the inputs found
    /// before it, no other can have become pending.
    pub(super) fn require_after(&mut self, connection: &Connection, aggregate: &TaskLifecycle, named: &[InputId]) -> Result<()> {
        if self.found_at.is_none_or(|found| found + 1 != aggregate.revision()) {
            return self.require(connection, aggregate);
        }
        self.require_named(connection, aggregate, named)?;
        self.found_at = Some(aggregate.revision());
        Ok(())
    }
    pub(super) fn require(&mut self, connection: &Connection, aggregate: &TaskLifecycle) -> Result<()> {
        if self.found_at != Some(aggregate.revision()) {
            self.find_pending(connection, aggregate)?;
            self.found_at = Some(aggregate.revision());
        }
        Ok(())
    }
    fn find_pending(&mut self, connection: &Connection, aggregate: &TaskLifecycle) -> Result<()> {
        let unknown: BTreeSet<&InputId> = aggregate.pending_inputs().into_iter().filter(|input| !self.stored.contains(*input)).collect();
        if unknown.len() < 2 {
            for input in unknown {
                self.look_up(connection, aggregate, input)?;
            }
            return Ok(());
        }
        // A task told many times keeps many inputs pending: one query finds them all stored, where
        // a query each costs what the task was told, again on every command that reads it.
        let named = serde_json::to_string(&unknown.iter().map(|input| input.as_str()).collect::<Vec<_>>())
            .map_err(|_| Error::MissingInput)?;
        let found: u64 = connection
            .prepare_cached("SELECT count(DISTINCT input_id) FROM lifecycle_inputs WHERE task_id=?1 AND input_id IN (SELECT value FROM json_each(?2))")?
            .query_row(params![aggregate.task().0, named], |row| crate::read_number(row, 0))?;
        unknown.iter().for_each(|_| crate::measure::input_checked());
        if found != unknown.len() as u64 {
            return Err(Error::MissingInput);
        }
        self.stored.extend(unknown.into_iter().cloned());
        Ok(())
    }
    fn require_named(&mut self, connection: &Connection, aggregate: &TaskLifecycle, named: &[InputId]) -> Result<()> {
        for input in named {
            if !aggregate.is_pending(input) || self.stored.contains(input) {
                continue;
            }
            self.look_up(connection, aggregate, input)?;
        }
        Ok(())
    }
    fn look_up(&mut self, connection: &Connection, aggregate: &TaskLifecycle, input: &InputId) -> Result<()> {
        crate::measure::input_checked();
        let exists: bool = connection
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM lifecycle_inputs WHERE task_id=?1 AND input_id=?2)")?
            .query_row(params![aggregate.task().0, input.as_str()], |row| row.get(0))?;
        if !exists {
            return Err(Error::MissingInput);
        }
        self.stored.insert(input.clone());
        Ok(())
    }
}

pub(super) fn save_relations(connection: &Connection, aggregate: &TaskLifecycle) -> Result<()> {
    let task = &aggregate.task().0;
    connection.execute(
        "DELETE FROM lifecycle_cards WHERE task_id=?1",
        params![task],
    )?;
    for (card, _) in aggregate.cards() {
        require_card(connection, task, &card.0, recipient(aggregate, card))?;
        connection.execute(
            "INSERT INTO lifecycle_cards(task_id,card_id) VALUES(?1,?2)",
            params![task, card.0],
        )?;
    }
    connection.execute(
        "DELETE FROM lifecycle_dependencies WHERE task_id=?1",
        params![task],
    )?;
    for dependency in aggregate.dependencies() {
        connection.execute(
            "INSERT INTO lifecycle_dependencies(task_id,dependency_id) VALUES(?1,?2)",
            params![task, dependency.0],
        )?;
    }
    connection.execute(
        "DELETE FROM lifecycle_delivery WHERE task_id=?1",
        params![task],
    )?;
    if let Some(delivery) = aggregate.delivery() {
        require_delivery(connection, task, &delivery.0)?;
        connection.execute(
            "INSERT INTO lifecycle_delivery(task_id,card_id) VALUES(?1,?2)",
            params![task, delivery.0],
        )?;
    }
    connection.execute(
        "DELETE FROM lifecycle_current_execution WHERE task_id=?1",
        params![task],
    )?;
    if let Some(stamp) = aggregate.execution() {
        for value in [
            stamp.task().0.as_str(),
            stamp.node().0.as_str(),
            stamp.instance().as_str(),
            stamp.conversation().as_str(),
            stamp.host().as_str(),
        ] {
            crate::identity(value)?;
        }
        let backend = if crate::through_sdk(stamp).is_ok() { "sdk" } else { "claude_bg" };
        connection.execute("INSERT INTO lifecycle_executions(task_id,generation,node_id,instance_id,conversation_id,host_id,backend) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(task_id,generation) DO NOTHING",
            params![task, crate::sql_number(stamp.generation())?, stamp.node().0, stamp.instance().as_str(), stamp.conversation().as_str(), stamp.host().as_str(), backend])?;
        let exact: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM lifecycle_executions WHERE task_id=?1 AND generation=?2 AND node_id=?3 AND instance_id=?4 AND conversation_id=?5 AND host_id=?6)",
            params![task, crate::sql_number(stamp.generation())?, stamp.node().0, stamp.instance().as_str(), stamp.conversation().as_str(), stamp.host().as_str()], |row| row.get(0))?;
        if !exact {
            return Err(Error::journal(aggregate.task(), aggregate.revision(), None, "ExecutionIdentity", None));
        }
        connection.execute(
            "INSERT INTO lifecycle_current_execution(task_id,generation,node_id) VALUES(?1,?2,?3)",
            params![task, crate::sql_number(stamp.generation())?, stamp.node().0],
        )?;
    }
    Ok(())
}

/// Who the card the task waits on is for: the orchestrator settles a stopped node's case, the user
/// every other card.
fn recipient(aggregate: &TaskLifecycle, card: &InteractionId) -> &'static str {
    match aggregate.card_owner(card) {
        Some(Owner::Orchestrator) => "orchestrator",
        _ => "user",
    }
}

fn require_card(connection: &Connection, task: &str, card: &str, recipient: &str) -> Result<()> {
    let need: Option<String> = connection.query_row("SELECT json_extract(card,'$.need') FROM interactions WHERE task_id=?1 AND id=?2 AND scope_kind='task' AND recipient_kind=?3 AND kind IN('question','action_request') AND answer IS NULL AND withdrawn=0 AND json_type(options)='array' AND json_extract(card,'$.kind') IN('decide','review','authorize','provide','test','do','problem') AND json_type(card,'$.need')='text'",
        params![task, card, recipient], |row| row.get(0)).optional()?;
    let need = need.ok_or(Error::InvalidCard)?;
    let trimmed = need.trim();
    if need.contains('\0')
        || trimmed.is_empty()
        || trimmed.contains('\n')
        || trimmed.chars().count() > 90
    {
        return Err(Error::InvalidCard);
    }
    Ok(())
}

fn values(connection: &Connection, sql: &str, task: &str) -> Result<BTreeSet<String>> {
    let mut statement = connection.prepare(sql)?;
    Ok(statement
        .query_map(params![task], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
pub(super) fn verify_relations(connection: &Connection, aggregate: &TaskLifecycle) -> Result<()> {
    let task = &aggregate.task().0;
    let cards = values(
        connection,
        "SELECT card_id FROM lifecycle_cards WHERE task_id=?1",
        task,
    )?;
    if cards
        != aggregate
            .cards()
            .iter()
            .map(|(card, _)| card.0.clone())
            .collect()
    {
        return Err(Error::journal(aggregate.task(), aggregate.revision(), None, "Cards", None));
    }
    for card in cards {
        let id = InteractionId(card);
        require_card(connection, task, &id.0, recipient(aggregate, &id))?;
    }
    if values(
        connection,
        "SELECT dependency_id FROM lifecycle_dependencies WHERE task_id=?1",
        task,
    )? != aggregate
        .dependencies()
        .iter()
        .map(|task| task.0.clone())
        .collect()
    {
        return Err(Error::journal(aggregate.task(), aggregate.revision(), None, "Dependencies", None));
    }
    let delivery: Option<String> = connection
        .query_row(
            "SELECT card_id FROM lifecycle_delivery WHERE task_id=?1",
            params![task],
            |row| row.get(0),
        )
        .optional()?;
    if delivery.as_deref() != aggregate.delivery().map(|card| card.0.as_str()) {
        return Err(Error::journal(aggregate.task(), aggregate.revision(), None, "Delivery", None));
    }
    if let Some(delivery) = delivery {
        require_delivery(connection, task, &delivery)?;
    }
    let current: Option<(u64, String, String, String, String)> = connection.query_row(
        "SELECT c.generation,e.node_id,e.instance_id,e.conversation_id,e.host_id FROM lifecycle_current_execution c JOIN lifecycle_executions e USING(task_id,generation) WHERE c.task_id=?1", params![task],
        |row| Ok((crate::read_number(row, 0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))).optional()?;
    match (aggregate.execution(), current) {
        (None, None) => {}
        (Some(stamp), Some((generation, node, instance, conversation, host)))
            if generation == stamp.generation()
                && node == stamp.node().0
                && instance == stamp.instance().as_str()
                && conversation == stamp.conversation().as_str()
                && host == stamp.host().as_str() => {}
        _ => return Err(Error::journal(aggregate.task(), aggregate.revision(), None, "CurrentExecution", None)),
    }
    Ok(())
}

pub(super) fn require_intents(connection: &Connection, aggregate: &TaskLifecycle) -> Result<()> {
    let Some(stamp) = aggregate.execution() else {
        return Ok(());
    };
    let has_launch: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM lifecycle_dispatches WHERE task_id=?1 AND generation=?2 AND kind='launch')", params![aggregate.task().0, crate::sql_number(stamp.generation())?], |row| row.get(0))?;
    if !has_launch {
        return Err(Error::MissingIntent);
    }
    for input in aggregate.pending_inputs() {
        let exists: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM lifecycle_dispatches WHERE task_id=?1 AND generation=?2 AND input_id=?3)", params![aggregate.task().0, crate::sql_number(stamp.generation())?, input.as_str()], |row| row.get(0))?;
        if !exists {
            return Err(Error::MissingIntent);
        }
    }
    Ok(())
}

fn require_delivery(connection: &Connection, task: &str, delivery: &str) -> Result<()> {
    let valid: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM interactions WHERE task_id=?1 AND id=?2 AND scope_kind='task' AND kind='delivery')", params![task, delivery], |row| row.get(0))?;
    if !valid {
        return Err(Error::InvalidCard);
    }
    Ok(())
}
