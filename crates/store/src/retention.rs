//! How long raw provider observations keep their bytes. The normalizer reads an observation only
//! while its checkpoint has not passed it; after that only its digest is read, to answer a copy the
//! host sends again, and only while its execution is its task's current one.
//!
//! Claimed commands remain available for replay after a crash. Uncertain dispatches keep both
//! their commands and input text for audit, even after cancellation or a new execution. Other
//! commands of retired executions and input texts of ended tasks can be released.
use super::*;

/// What one bounded retention pass changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EvidenceRetention {
    /// Normalized observations that kept only their digest.
    pub released: usize,
    /// Digests of executions that are no longer their task's current one, removed.
    pub removed: usize,
    /// Commands of executions that are no longer their task's current one, removed.
    pub commands_removed: usize,
    /// Texts of inputs of done or cancelled tasks, let go.
    pub texts_released: usize,
}

/// The inputs whose texts a retention pass let go of, by task.
pub type ReleasedTexts = std::collections::BTreeMap<TaskId, BTreeSet<InputId>>;

impl LifecycleTransaction<'_> {
    /// Releases up to `limit` normalized observations still holding their bytes, and removes up
    /// to `limit` released ones of executions no longer current. The checkpoint's observation and
    /// the ones not normalized yet keep their bytes. Removes up to `limit` commands of executions
    /// no longer current, and lets go of up to `limit` input texts of ended tasks, which it names
    /// by task: the domain's journals keep none of them either. Uncertain dispatches retain their
    /// commands and input texts.
    pub fn retain_evidence(&mut self, limit: usize) -> Result<(EvidenceRetention, ReleasedTexts)> {
        staging!(self, {
            let limit = i64::try_from(limit).map_err(|_| Error::InvalidInput)?;
            let released = self.transaction.execute(
                "UPDATE provider_observations SET bytes=?1 WHERE rowid IN(
                   SELECT o.rowid FROM provider_observations o JOIN provider_normalization_checkpoints c ON c.task_id=o.task_id AND c.generation=o.generation
                   WHERE o.cursor<c.cursor AND (length(o.bytes)>1 OR o.bytes IS NOT ?1) LIMIT ?2)",
                params![NORMALIZED_EVIDENCE, limit],
            )?;
            let removed = self.transaction.execute(
                "DELETE FROM provider_observations WHERE rowid IN(
                   SELECT o.rowid FROM provider_observations o WHERE length(o.bytes)=1 AND o.bytes=?1
                   AND NOT EXISTS(SELECT 1 FROM lifecycle_current_execution c WHERE c.task_id=o.task_id AND c.generation=o.generation) LIMIT ?2)",
                params![NORMALIZED_EVIDENCE, limit],
            )?;
            let commands_removed = self.transaction.execute(
                "DELETE FROM provider_commands WHERE intent_id IN(
                   SELECT p.intent_id FROM provider_commands p
                   WHERE NOT EXISTS(SELECT 1 FROM lifecycle_current_execution c WHERE c.task_id=p.task_id AND c.generation=p.generation)
                   AND NOT EXISTS(SELECT 1 FROM lifecycle_dispatches d WHERE d.id=p.intent_id AND d.status IN('claimed','uncertain')) LIMIT ?1)",
                [limit],
            )?;
            let mut texts = ReleasedTexts::new();
            let mut texts_released = 0;
            // Only the inputs of ended tasks are read, and the uncertain dispatches are listed
            // once: a check per input through its task's dispatches walked every dispatch of an
            // open task for each of its inputs, a minute under the writer for a task with tens of
            // thousands of each.
            let mut statement = self.transaction.prepare(
                "UPDATE lifecycle_inputs SET body=NULL WHERE rowid IN(
                   SELECT i.rowid FROM lifecycle_inputs i
                   WHERE i.task_id IN(SELECT id FROM tasks WHERE state IN('done','cancelled')) AND i.body IS NOT NULL
                   AND (i.task_id,i.input_id) NOT IN(SELECT task_id,input_id FROM lifecycle_dispatches WHERE status='uncertain') LIMIT ?1)
                 RETURNING task_id,input_id",
            )?;
            let mut rows = statement.query([limit])?;
            while let Some(row) = rows.next()? {
                let (task, input) = (TaskId::from(row.get::<_, String>(0)?), InputId::new(row.get::<_, String>(1)?)?);
                texts.entry(task).or_default().insert(input);
                texts_released += 1;
            }
            Ok((EvidenceRetention { released, removed, commands_removed, texts_released }, texts))
        })
    }
}
