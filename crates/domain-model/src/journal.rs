//! The journals of the domain's tasks, shared between the states of consecutive revisions: a
//! command copies none of them and only adds records to the ones it decides on.
use super::{DomainError, LifecycleRecord, TaskId};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use alondra_domain::InputId;
use std::collections::BTreeSet;
use std::sync::Arc;

/// A task's lifecycle records, in order. It only grows: records are added at its end and never
/// removed, nor changed but to let go of the texts of inputs the store let go of once the task
/// ended (`forget_texts`). Cloning it shares the records.
///
/// A summarized journal starts with its `Summarized` record and the records it keeps, which stand
/// for every record up to the summary's revision: its length and positions count those records
/// as the journal had them, so the record after the summary is still at the revision it applies at
/// plus one.
#[derive(Clone, Default)]
pub struct Journal(Arc<rpds::VectorSync<LifecycleRecord>>, Arc<Lasts>);

/// Where the last record of each kind a journal holds is among the records it keeps: what a
/// reader looking back for the last record of a few kinds reads, without walking the records
/// after it.
type Lasts = Vec<(std::mem::Discriminant<LifecycleRecord>, usize)>;

fn noted(lasts: &mut Lasts, record: &LifecycleRecord, at: usize) {
    let kind = std::mem::discriminant(record);
    match lasts.iter_mut().find(|(noted, _)| *noted == kind) {
        Some(last) => last.1 = at,
        None => lasts.push((kind, at)),
    }
}

impl Journal {
    pub fn push(&mut self, record: LifecycleRecord) {
        noted(Arc::make_mut(&mut self.1), &record, self.0.len());
        Arc::make_mut(&mut self.0).push_back_mut(record);
    }
    /// What `find` gives for the last record it gives anything for, looking back from the end:
    /// `journal.iter().rev().find_map(find)`. It reads only the last record of each kind, so
    /// `find` must give something for every record of a kind it gives something for.
    pub fn last_of<'a, T>(&'a self, mut find: impl FnMut(&'a LifecycleRecord) -> Option<T>) -> Option<T> {
        let mut lasts: Vec<usize> = self.1.iter().map(|(_, at)| *at).collect();
        lasts.sort_unstable_by(|a, b| b.cmp(a));
        let found = lasts.into_iter().find_map(|at| self.0.get(at).and_then(&mut find).map(|value| (at, value)));
        #[cfg(test)]
        assert_eq!(found.as_ref().map(|(at, _)| *at), self.0.iter().rposition(|record| find(record).is_some()), "a kind find reads gives nothing for some of its records");
        found.map(|(_, value)| value)
    }
    pub fn len(&self) -> usize {
        self.0.len() + self.summarized()
    }
    /// How many records the summary at its start stands for beyond itself and the ones it keeps.
    fn summarized(&self) -> usize {
        match self.0.first() {
            Some(LifecycleRecord::Summarized { revision, kept, .. }) => usize::try_from(*revision).unwrap_or(usize::MAX).saturating_sub(*kept),
            _ => 0,
        }
    }
    /// The position among the records kept of the record at `index` of the whole journal; the
    /// summary's own for a record it summarized.
    fn stored(&self, index: usize) -> usize {
        let summarized = self.summarized();
        if summarized == 0 {
            return index;
        }
        let first_after = self.0.first().map_or(0, |summary| match summary {
            LifecycleRecord::Summarized { kept, .. } => kept + 1,
            _ => 1,
        });
        if index + 1 > summarized + first_after { index - summarized } else { 0 }
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &LifecycleRecord> + ExactSizeIterator {
        self.0.iter()
    }
    pub fn first(&self) -> Option<&LifecycleRecord> {
        self.0.first()
    }
    pub fn last(&self) -> Option<&LifecycleRecord> {
        self.0.last()
    }
    pub fn get(&self, index: usize) -> Option<&LifecycleRecord> {
        self.0.get(self.stored(index))
    }
    /// The records from `from` on; the whole summary and what it keeps when `from` is one of the
    /// records it summarized.
    pub fn since(&self, from: usize) -> impl Iterator<Item = &LifecycleRecord> {
        // Reading each record by its position reaches the first one at once, where skipping walks
        // every record before it: a command saves the few records it added to a long journal.
        (self.stored(from)..self.0.len()).filter_map(|at| self.0.get(at))
    }
    /// The summary that stands first in the journal, when it was summarized.
    pub fn summary(&self) -> Option<&LifecycleRecord> {
        self.0.first().filter(|record| matches!(record, LifecycleRecord::Summarized { .. }))
    }
    /// Whether both hold the very same records, not copies of them.
    pub fn shares_records_with(&self, other: &Journal) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub fn starts_with(&self, prefix: &Journal) -> bool {
        prefix.0.len() <= self.0.len() && (Arc::ptr_eq(&self.0, &prefix.0) || self.iter().zip(prefix.iter()).all(|(a, b)| a == b))
    }
    pub fn to_vec(&self) -> Vec<LifecycleRecord> {
        self.iter().cloned().collect()
    }
    /// Adds `more` to the words of `input`, one this journal gained in the step still being decided:
    /// whether a record tells it.
    pub(crate) fn say_more(&mut self, input: &str, more: &str) -> bool {
        let found = self.0.iter().enumerate().rev().find_map(|(at, record)| {
            let mut record = record.clone();
            record.say_more(input, more).then_some((at, record))
        });
        let Some((at, record)) = found else { return false };
        Arc::make_mut(&mut self.0).set_mut(at, record);
        true
    }
    /// The records keep no text for `inputs`, as a journal read back from a store that let go of
    /// those texts reads. Whether any record changed.
    pub fn forget_texts(&mut self, inputs: &BTreeSet<InputId>) -> bool {
        let forgotten: Vec<(usize, LifecycleRecord)> = self.0.iter().enumerate()
            .filter_map(|(index, record)| {
                let mut record = record.clone();
                record.forget_text(inputs).then_some((index, record))
            })
            .collect();
        // A record that lets go of its text keeps its kind, so where each kind is last stays.
        let records = if forgotten.is_empty() { return false } else { Arc::make_mut(&mut self.0) };
        for (index, record) in forgotten {
            records.set_mut(index, record);
        }
        true
    }
}

impl PartialEq for Journal {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}
impl Eq for Journal {}

impl PartialEq<Vec<LifecycleRecord>> for Journal {
    fn eq(&self, other: &Vec<LifecycleRecord>) -> bool {
        self.0.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl PartialEq<Journal> for Vec<LifecycleRecord> {
    fn eq(&self, other: &Journal) -> bool {
        other == self
    }
}

impl std::fmt::Debug for Journal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl std::ops::Index<usize> for Journal {
    type Output = LifecycleRecord;
    fn index(&self, index: usize) -> &LifecycleRecord {
        &self.0[self.stored(index)]
    }
}

impl FromIterator<LifecycleRecord> for Journal {
    fn from_iter<I: IntoIterator<Item = LifecycleRecord>>(records: I) -> Self {
        let mut journal = Journal::default();
        journal.extend(records);
        journal
    }
}

impl From<Vec<LifecycleRecord>> for Journal {
    fn from(records: Vec<LifecycleRecord>) -> Self {
        records.into_iter().collect()
    }
}

impl Extend<LifecycleRecord> for Journal {
    fn extend<I: IntoIterator<Item = LifecycleRecord>>(&mut self, records: I) {
        let (journal, lasts) = (Arc::make_mut(&mut self.0), Arc::make_mut(&mut self.1));
        for record in records {
            noted(lasts, &record, journal.len());
            journal.push_back_mut(record);
        }
    }
}

impl<'a> IntoIterator for &'a Journal {
    type Item = &'a LifecycleRecord;
    type IntoIter = <&'a rpds::VectorSync<LifecycleRecord> as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl Serialize for Journal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de> Deserialize<'de> for Journal {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<LifecycleRecord>::deserialize(deserializer).map(Journal::from)
    }
}

/// Where the records of a journal let go of in memory are read from again: the store that kept
/// them.
pub trait JournalSource: Send + Sync {
    /// Every record of `task`'s journal, in order, as a load of the domain would read them.
    fn read(&self, task: &TaskId) -> Result<Vec<LifecycleRecord>, DomainError>;
}

/// Every task's journal, by task. A task that is done or cancelled keeps no records here: its
/// lifecycle says where it ended, the store keeps its events, and only how many it keeps is
/// known (`released`). Whoever adds a record to such a task finds its records read back first.
#[derive(Clone, Default)]
pub struct Journals {
    resident: crate::PersistentMap<TaskId, Journal>,
    released: crate::PersistentMap<TaskId, usize>,
    source: Option<Arc<dyn JournalSource>>,
}

impl Journals {
    pub fn new() -> Self {
        Self::default()
    }
    /// Where the records of a released journal are read back from.
    pub fn read_from(&mut self, source: Arc<dyn JournalSource>) {
        self.source = Some(source);
    }
    /// `task`'s journal whether its records are in memory or were released, in which case they are
    /// read from the store.
    pub fn read(&self, task: &TaskId) -> Result<Journal, DomainError> {
        if let Some(journal) = self.resident.get(task) {
            return Ok(journal.clone());
        }
        if !self.released.contains_key(task) {
            return Err(DomainError::new("lifecycle_journal", format!("Task {task} has no lifecycle journal")));
        }
        let source = self.source.as_ref().ok_or_else(|| DomainError::new("lifecycle_journal", format!("The journal of task {task} was released and has no store to be read from")))?;
        source.read(task).map(Journal::from)
    }
    /// The records of `task`'s journal, when it has them in memory.
    pub fn get(&self, task: &TaskId) -> Option<&Journal> {
        self.resident.get(task)
    }
    pub fn get_mut(&mut self, task: &TaskId) -> Option<&mut Journal> {
        self.resident.get_mut(task)
    }
    pub fn insert(&mut self, task: TaskId, journal: impl Into<Journal>) -> Option<Journal> {
        self.released.remove(&task);
        self.resident.insert(task, journal.into())
    }
    pub fn remove(&mut self, task: &TaskId) -> Option<Journal> {
        self.released.remove(task);
        self.resident.remove(task)
    }
    /// Whether `task` has a journal, in memory or released.
    pub fn contains_key(&self, task: &TaskId) -> bool {
        self.resident.contains_key(task) || self.released.contains_key(task)
    }
    /// The tasks whose records are in memory.
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &TaskId> + ExactSizeIterator {
        self.resident.keys()
    }
    /// Every journal whose records are in memory, by task.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&TaskId, &Journal)> + ExactSizeIterator {
        self.resident.iter()
    }
    pub fn len(&self) -> usize {
        self.resident.len() + self.released.len()
    }
    pub fn is_empty(&self) -> bool {
        self.resident.is_empty() && self.released.is_empty()
    }
    /// How many records `task`'s journal holds; none when it has no journal.
    pub fn records(&self, task: &TaskId) -> usize {
        self.resident.get(task).map(Journal::len).or_else(|| self.released.get(task).copied()).unwrap_or(0)
    }
    /// Whether the records of `task`'s journal are not in memory.
    pub fn is_released(&self, task: &TaskId) -> bool {
        self.released.contains_key(task)
    }
    /// Whether the records of a journal let go of can be read back.
    pub fn can_release(&self) -> bool {
        self.source.is_some()
    }
    /// Lets go of the records of `task`'s journal, whose events the store keeps. Whether it did:
    /// without a store to read them back from, the records stay where they are.
    pub fn release(&mut self, task: &TaskId) -> bool {
        let records = self.records(task);
        self.release_counted(task, records)
    }
    /// `release`, for a journal of `records` records in the store that a load may have left unread.
    pub fn release_counted(&mut self, task: &TaskId, records: usize) -> bool {
        if !self.can_release() || self.resident.remove(task).is_none() {
            return false;
        }
        self.released.insert(task.clone(), records);
        true
    }
    /// Adds `record` to `task`'s journal, reading its records back first when they were released.
    pub fn push(&mut self, task: &TaskId, record: LifecycleRecord) -> Result<(), DomainError> {
        self.restore(task)?;
        self.resident.get_mut(task).ok_or_else(|| DomainError::new("lifecycle_journal", format!("Task {task} has no lifecycle journal")))?.push(record);
        Ok(())
    }
    /// The records of a released journal back in memory.
    pub fn restore(&mut self, task: &TaskId) -> Result<(), DomainError> {
        let Some(&stored) = self.released.get(task) else { return Ok(()) };
        let source = self.source.as_ref().ok_or_else(|| DomainError::new("lifecycle_journal", format!("The journal of task {task} was released and has no store to be read from")))?;
        let journal: Journal = source.read(task)?.into();
        if journal.len() != stored {
            return Err(DomainError::new("lifecycle_journal", format!("The journal of task {task} read back {} records, not the {stored} it released", journal.len())));
        }
        self.released.remove(task);
        self.resident.insert(task.clone(), journal);
        Ok(())
    }
    /// The tasks whose journal in `next` holds more records than here. Journals only grow, so
    /// that is every journal `next` changed.
    pub fn grown<'a>(&'a self, next: &'a Journals) -> impl Iterator<Item = (&'a TaskId, &'a Journal)> {
        let written = next.resident.written_since(&self.resident);
        let journals: Vec<_> = match written {
            Some(written) => written.iter().filter_map(|task| next.resident.get_key_value(task)).collect(),
            None => next.iter().collect(),
        };
        journals.into_iter().filter(|(task, journal)| journal.len() != self.records(task))
    }
}

impl PartialEq for Journals {
    fn eq(&self, other: &Self) -> bool {
        self.resident == other.resident && self.released == other.released
    }
}
impl Eq for Journals {}

impl Serialize for Journals {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.resident.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Journals {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        crate::PersistentMap::<TaskId, Journal>::deserialize(deserializer).map(|resident| Journals { resident, ..Default::default() })
    }
}

impl std::fmt::Debug for Journals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.resident.fmt(f)
    }
}

impl std::ops::Index<&TaskId> for Journals {
    type Output = Journal;
    fn index(&self, task: &TaskId) -> &Journal {
        &self.resident[task]
    }
}

impl<'a> IntoIterator for &'a Journals {
    type Item = (&'a TaskId, &'a Journal);
    type IntoIter = Box<dyn DoubleEndedIterator<Item = (&'a TaskId, &'a Journal)> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.resident.iter())
    }
}

impl IntoIterator for Journals {
    type Item = (TaskId, Journal);
    type IntoIter = std::vec::IntoIter<(TaskId, Journal)>;
    fn into_iter(self) -> Self::IntoIter {
        self.resident.into_iter()
    }
}

impl Extend<(TaskId, Journal)> for Journals {
    fn extend<I: IntoIterator<Item = (TaskId, Journal)>>(&mut self, journals: I) {
        for (task, journal) in journals {
            self.insert(task, journal);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Stored(Vec<LifecycleRecord>);
    impl JournalSource for Stored {
        fn read(&self, _: &TaskId) -> Result<Vec<LifecycleRecord>, DomainError> {
            Ok(self.0.clone())
        }
    }

    fn planned() -> Vec<LifecycleRecord> {
        vec![LifecycleRecord::Planned { input: "first".into() }]
    }

    #[test]
    fn a_journal_with_no_store_to_read_it_back_stays_in_memory() {
        let task = TaskId::from("ended");
        let mut journals = Journals::new();
        journals.insert(task.clone(), planned());

        assert!(!journals.release(&task));

        assert!(!journals.is_released(&task));
        assert_eq!(journals.get(&task).map(Journal::len), Some(1));
    }

    #[test]
    fn a_journal_with_a_store_is_released_and_read_back() {
        let task = TaskId::from("ended");
        let mut journals = Journals::new();
        journals.read_from(Arc::new(Stored(planned())));
        journals.insert(task.clone(), planned());

        assert!(journals.release(&task));
        assert!(journals.get(&task).is_none());
        journals.restore(&task).unwrap();

        assert_eq!(journals.get(&task).map(Journal::len), Some(1));
    }
}
