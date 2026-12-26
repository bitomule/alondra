//! A map whose clones share their entries: copying the domain's state for a command costs what the
//! command changes, not how many tasks, cards and requests the domain holds. A clone also remembers
//! which version of a map it was taken from and the keys written since, so comparing it with that
//! map reads only those keys. It remembers the version by number, so the map it was taken from is
//! freed as soon as nothing else holds it.
use rpds::RedBlackTreeMapSync;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Borrow;
use std::collections::BTreeSet;
use std::ops::{Index, RangeBounds};
use std::sync::Arc;

/// How many written keys a clone remembers. Past it, comparing with its origin walks both maps.
const REMEMBERED_WRITES: usize = 1024;

/// An ordered map that shares what a clone of it holds. Changing an entry copies that entry and
/// the path to it, never the others.
pub struct PersistentMap<K: Ord, V> {
    entries: RedBlackTreeMapSync<K, V>,
    /// This version of the map: a number no other version of any map has. Every write gives the
    /// map a new one; a clone keeps it until it writes.
    version: u64,
    since: Since<K>,
}

/// The version of the map a clone was taken from, and the keys written in the clone since, while
/// they are few.
struct Since<K: Ord> {
    origin: Option<u64>,
    written: Option<BTreeSet<K>>,
}

impl<K: Ord> Since<K> {
    fn none() -> Self {
        Self { origin: None, written: None }
    }
}

/// The keys of the entries a condition chose in one version of a map: with them, choosing the same
/// entries in a clone of that version reads only them and what the clone wrote.
pub struct Selection<K: Ord> {
    version: u64,
    keys: Arc<BTreeSet<K>>,
}

/// No version of a map has this number, so nothing is read from an empty selection.
const NO_VERSION: u64 = 0;

impl<K: Ord> Clone for Selection<K> {
    fn clone(&self) -> Self {
        Self { version: self.version, keys: Arc::clone(&self.keys) }
    }
}

impl<K: Ord> Default for Selection<K> {
    fn default() -> Self {
        Self { version: NO_VERSION, keys: Arc::default() }
    }
}

/// A version no map had before.
fn new_version() -> u64 {
    static VERSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    VERSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl<K: Ord, V> Clone for PersistentMap<K, V> {
    fn clone(&self) -> Self {
        Self { entries: self.entries.clone(), version: self.version, since: Since { origin: Some(self.version), written: Some(BTreeSet::new()) } }
    }
}

impl<K: Ord, V> Default for PersistentMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Ord, V> PersistentMap<K, V> {
    pub fn new() -> Self {
        Self { entries: RedBlackTreeMapSync::new_sync(), version: new_version(), since: Since::none() }
    }
    pub fn len(&self) -> usize {
        self.entries.size()
    }
    pub fn clear(&mut self) {
        self.entries = RedBlackTreeMapSync::new_sync();
        self.version = new_version();
        self.since.written = None;
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn get<Q: ?Sized + Ord>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.entries.get(key)
    }
    pub fn get_key_value<Q: ?Sized + Ord>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
    {
        self.entries.get_key_value(key)
    }
    pub fn contains_key<Q: ?Sized + Ord>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.entries.contains_key(key)
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&K, &V)> + ExactSizeIterator {
        self.entries.iter()
    }
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &K> + ExactSizeIterator {
        self.entries.keys()
    }
    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> + ExactSizeIterator {
        self.entries.values()
    }
    pub fn first_key_value(&self) -> Option<(&K, &V)> {
        self.entries.first()
    }
    pub fn last_key_value(&self) -> Option<(&K, &V)> {
        self.entries.last()
    }
    pub fn range<Q: ?Sized + Ord, R: RangeBounds<Q>>(&self, range: R) -> impl DoubleEndedIterator<Item = (&K, &V)>
    where
        K: Borrow<Q>,
    {
        self.entries.range(range)
    }
    /// Whether both maps are the very same one, not equal copies.
    pub fn is_same_as(&self, other: &Self) -> bool {
        self.entries.ptr_eq(&other.entries)
    }
    /// The keys written since this map was cloned from `earlier`, when `earlier` has not changed
    /// since and the writes were few enough to remember.
    pub(crate) fn written_since(&self, earlier: &Self) -> Option<&BTreeSet<K>> {
        self.written_since_version(earlier.version)
    }
    pub(crate) fn written_since_version(&self, version: u64) -> Option<&BTreeSet<K>> {
        if self.since.origin == Some(version) { self.since.written.as_ref() } else { None }
    }
    pub(crate) fn version(&self) -> u64 {
        self.version
    }
    /// The entries `chosen` chooses, in key order. When `kept` is what the same condition chose in
    /// this version of the map or in the one it was cloned from, the others are not read.
    pub(crate) fn choose<'a>(&'a self, kept: &Selection<K>, chosen: impl Fn(&V) -> bool) -> Vec<(&'a K, &'a V)> {
        let entry = |key: &K| self.entries.get_key_value(key).filter(|(_, value)| chosen(value));
        if kept.version == self.version {
            return kept.keys.iter().filter_map(entry).collect();
        }
        match self.written_since_version(kept.version) {
            Some(written) => kept.keys.union(written).filter_map(entry).collect(),
            None => self.entries.iter().filter(|(_, value)| chosen(value)).collect(),
        }
    }
}

/// Whether two entries are equal. A map and its clones share every entry neither changed, so an
/// entry still shared is the same value and is not compared field by field: comparing a domain
/// with the one a command left costs what the command changed.
pub fn same_entry<V: PartialEq>(a: &V, b: &V) -> bool {
    std::ptr::eq(a, b) || a == b
}

impl<K: Ord, V: PartialEq> PersistentMap<K, V> {
    /// Whether the map holds `value` under `key`.
    pub fn holds<Q: ?Sized + Ord>(&self, key: &Q, value: &V) -> bool
    where
        K: Borrow<Q>,
    {
        self.get(key).is_some_and(|held| same_entry(held, value))
    }
}

/// What differs between a map and an earlier one.
pub struct Changes<'a, K> {
    /// The keys the map holds that the earlier one lacked or held another value for.
    pub changed: Vec<&'a K>,
    /// The keys the earlier map held that this one no longer has.
    pub removed: Vec<&'a K>,
}

impl<K: Ord, V: PartialEq> PersistentMap<K, V> {
    /// Compares the two maps entry by entry, allocating only for the entries that differ.
    pub fn changes_from<'a>(&'a self, earlier: &'a Self) -> Changes<'a, K> {
        let mut changes = Changes { changed: vec![], removed: vec![] };
        if self.is_same_as(earlier) {
            return changes;
        }
        if let Some(written) = self.written_since(earlier) {
            for key in written {
                match (self.entries.get_key_value(key), earlier.entries.get(key)) {
                    (Some((key, new)), Some(old)) if !same_entry(new, old) => changes.changed.push(key),
                    (Some((key, _)), None) => changes.changed.push(key),
                    (None, Some(_)) => changes.removed.extend(earlier.entries.get_key_value(key).map(|(key, _)| key)),
                    _ => {}
                }
            }
            return changes;
        }
        let (mut now, mut before) = (self.iter().peekable(), earlier.iter().peekable());
        loop {
            match (now.peek(), before.peek()) {
                (None, None) => return changes,
                (Some(_), None) => changes.changed.extend(now.next().map(|(key, _)| key)),
                (None, Some(_)) => changes.removed.extend(before.next().map(|(key, _)| key)),
                (Some((new, _)), Some((old, _))) => match new.cmp(old) {
                    std::cmp::Ordering::Less => changes.changed.extend(now.next().map(|(key, _)| key)),
                    std::cmp::Ordering::Greater => changes.removed.extend(before.next().map(|(key, _)| key)),
                    std::cmp::Ordering::Equal => {
                        if let (Some((key, new)), Some((_, old))) = (now.next(), before.next()) {
                            if !same_entry(new, old) {
                                changes.changed.push(key);
                            }
                        }
                    }
                },
            }
        }
    }
}

impl<K: Ord + Clone, V> PersistentMap<K, V> {
    /// What `chosen` chooses in this version of the map, read from what it chose before.
    pub(crate) fn select(&self, kept: &Selection<K>, chosen: impl Fn(&V) -> bool) -> Selection<K> {
        let entries = self.choose(kept, chosen);
        let same = entries.len() == kept.keys.len() && entries.iter().zip(kept.keys.iter()).all(|((key, _), kept)| *key == kept);
        let keys = if same { Arc::clone(&kept.keys) } else { Arc::new(entries.into_iter().map(|(key, _)| key.clone()).collect()) };
        Selection { version: self.version, keys }
    }
}

impl<K: Ord + Clone, V: Clone> PersistentMap<K, V> {
    fn wrote(&mut self, key: &K) {
        self.version = new_version();
        if let Some(written) = &mut self.since.written {
            if written.len() < REMEMBERED_WRITES {
                written.insert(key.clone());
            } else {
                self.since.written = None;
            }
        }
    }
    fn wrote_borrowed<Q: ?Sized + Ord>(&mut self, key: &Q)
    where
        K: Borrow<Q>,
    {
        if let Some((key, _)) = self.entries.get_key_value(key) {
            let key = key.clone();
            self.wrote(&key);
        }
    }
    /// Puts `value` under `key`, whatever it held.
    pub fn set(&mut self, key: K, value: V) {
        self.wrote(&key);
        self.entries.insert_mut(key, value);
    }
    /// Takes `key` out, if the map has it.
    pub fn unset<Q: ?Sized + Ord>(&mut self, key: &Q)
    where
        K: Borrow<Q>,
    {
        if self.entries.contains_key(key) {
            self.wrote_borrowed(key);
            self.entries.remove_mut(key);
        }
    }
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let replaced = self.entries.get(&key).cloned();
        self.wrote(&key);
        self.entries.insert_mut(key, value);
        replaced
    }
    pub fn remove<Q: ?Sized + Ord>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let removed = self.entries.get(key).cloned();
        self.wrote_borrowed(key);
        self.entries.remove_mut(key);
        removed
    }
    pub fn get_mut<Q: ?Sized + Ord>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        if !self.entries.contains_key(key) {
            return None;
        }
        self.wrote_borrowed(key);
        self.entries.get_mut(key)
    }
    /// The entry of `key`, made with `make` when the map has none, to change in place.
    pub fn get_or_insert_with(&mut self, key: K, make: impl FnOnce() -> V) -> &mut V {
        if !self.entries.contains_key(&key) {
            self.entries.insert_mut(key.clone(), make());
        }
        self.wrote(&key);
        self.entries.get_mut(&key).expect("the entry was just found or inserted")
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) {
        let dropped: Vec<K> = self.entries.iter().filter(|(key, value)| !keep(key, value)).map(|(key, _)| key.clone()).collect();
        for key in dropped {
            self.wrote(&key);
            self.entries.remove_mut(&key);
        }
    }
    /// Changes the entries `chosen` says, one by one: the others are not copied.
    pub fn update_where(&mut self, mut chosen: impl FnMut(&K, &V) -> bool, mut change: impl FnMut(&K, &mut V)) {
        let keys: Vec<K> = self.entries.iter().filter(|(key, value)| chosen(key, value)).map(|(key, _)| key.clone()).collect();
        for key in keys {
            self.wrote(&key);
            if let Some(value) = self.entries.get_mut(&key) {
                change(&key, value);
            }
        }
    }
    /// The first entry `chosen` says, to change in place.
    pub fn find_mut(&mut self, mut chosen: impl FnMut(&K, &V) -> bool) -> Option<&mut V> {
        let key = self.entries.iter().find(|(key, value)| chosen(key, value)).map(|(key, _)| key.clone())?;
        self.wrote(&key);
        self.entries.get_mut(&key)
    }
    /// Changes every entry, copying each one that a clone of the map shares.
    pub fn update_all(&mut self, change: impl FnMut(&K, &mut V)) {
        self.update_where(|_, _| true, change);
    }
}

impl<K: Ord + Clone, V: Clone> FromIterator<(K, V)> for PersistentMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        let mut map = Self::new();
        map.extend(entries);
        map
    }
}

impl<K: Ord + Clone, V: Clone> Extend<(K, V)> for PersistentMap<K, V> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, entries: I) {
        for (key, value) in entries {
            self.wrote(&key);
            self.entries.insert_mut(key, value);
        }
    }
}

impl<K: Ord + Clone, V: Clone, const N: usize> From<[(K, V); N]> for PersistentMap<K, V> {
    fn from(entries: [(K, V); N]) -> Self {
        entries.into_iter().collect()
    }
}

impl<K: Ord + Clone, V: Clone> From<std::collections::BTreeMap<K, V>> for PersistentMap<K, V> {
    fn from(entries: std::collections::BTreeMap<K, V>) -> Self {
        entries.into_iter().collect()
    }
}

impl<K: Ord + Clone, V: Clone> IntoIterator for PersistentMap<K, V> {
    type Item = (K, V);
    type IntoIter = std::vec::IntoIter<(K, V)>;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter().map(|(key, value)| (key.clone(), value.clone())).collect::<Vec<_>>().into_iter()
    }
}

impl<K: Ord + Clone, V: Clone> PersistentMap<K, V> {
    pub fn into_values(self) -> impl Iterator<Item = V> {
        self.entries.values().cloned().collect::<Vec<_>>().into_iter()
    }
}

impl<'a, K: Ord, V> IntoIterator for &'a PersistentMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = Box<dyn DoubleEndedIterator<Item = (&'a K, &'a V)> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.entries.iter())
    }
}

impl<K: Ord + Borrow<Q>, Q: ?Sized + Ord, V> Index<&Q> for PersistentMap<K, V> {
    type Output = V;
    fn index(&self, key: &Q) -> &V {
        self.entries.get(key).expect("no entry found for key")
    }
}

impl<K: Ord, V: PartialEq> PartialEq for PersistentMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        if self.is_same_as(other) {
            return true;
        }
        if self.written_since(other).is_some() || other.written_since(self).is_some() {
            let changes = if self.written_since(other).is_some() { self.changes_from(other) } else { other.changes_from(self) };
            return changes.changed.is_empty() && changes.removed.is_empty();
        }
        self.len() == other.len() && self.iter().zip(other.iter()).all(|(a, b)| a.0 == b.0 && same_entry(a.1, b.1))
    }
}

impl<K: Ord, V: Eq> Eq for PersistentMap<K, V> {}

impl<K: Ord + std::fmt::Debug, V: std::fmt::Debug> std::fmt::Debug for PersistentMap<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<K: Ord + Serialize, V: Serialize> Serialize for PersistentMap<K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter())
    }
}

impl<'de, K: Ord + Clone + Deserialize<'de>, V: Clone + Deserialize<'de>> Deserialize<'de> for PersistentMap<K, V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        std::collections::BTreeMap::<K, V>::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::{PersistentMap, REMEMBERED_WRITES, Selection};

    fn map(entries: impl IntoIterator<Item = (u32, String)>) -> PersistentMap<u32, String> {
        entries.into_iter().collect()
    }

    fn walked<'a>(now: &'a PersistentMap<u32, String>, earlier: &'a PersistentMap<u32, String>) -> (Vec<u32>, Vec<u32>) {
        let changes = now.changes_from(earlier);
        (changes.changed.into_iter().copied().collect(), changes.removed.into_iter().copied().collect())
    }

    /// What a walk over both maps finds, without the keys the clone remembers.
    fn whole<'a>(now: &'a PersistentMap<u32, String>, earlier: &'a PersistentMap<u32, String>) -> (Vec<u32>, Vec<u32>) {
        let changed = now.iter().filter(|(key, value)| earlier.get(*key) != Some(*value)).map(|(key, _)| *key).collect();
        let removed = earlier.keys().filter(|key| !now.contains_key(*key)).copied().collect();
        (changed, removed)
    }

    #[test]
    fn a_clone_reports_only_what_it_wrote_and_changed() {
        let earlier = map((0..100).map(|n| (n, format!("entry {n}"))));
        let mut now = earlier.clone();
        now.set(3, "changed".into());
        now.set(5, "entry 5".into());
        now.unset(&7);
        now.set(200, "new".into());
        *now.get_mut(&9).unwrap() = "changed too".into();

        assert_eq!(walked(&now, &earlier), (vec![3, 9, 200], vec![7]));
        assert_eq!(walked(&now, &earlier), whole(&now, &earlier));
        assert!(now != earlier);
    }

    #[test]
    fn a_clone_of_an_unchanged_clone_compares_with_the_first_map() {
        let earlier = map((0..10).map(|n| (n, format!("entry {n}"))));
        let middle = earlier.clone();
        let mut now = middle.clone();
        now.set(4, "changed".into());

        assert_eq!(walked(&now, &earlier), (vec![4], vec![]));
        assert_eq!(walked(&now, &middle), (vec![4], vec![]));
    }

    #[test]
    fn a_clone_of_a_changed_clone_still_finds_every_change_from_the_first_map() {
        let earlier = map((0..10).map(|n| (n, format!("entry {n}"))));
        let mut middle = earlier.clone();
        middle.set(1, "changed first".into());
        let mut now = middle.clone();
        now.set(2, "changed second".into());

        assert_eq!(walked(&now, &earlier), (vec![1, 2], vec![]));
        assert_eq!(walked(&now, &middle), (vec![2], vec![]));
    }

    #[test]
    fn a_key_removed_and_put_back_with_its_value_is_no_change() {
        let earlier = map((0..10).map(|n| (n, format!("entry {n}"))));
        let mut now = earlier.clone();
        now.unset(&6);
        now.set(6, "entry 6".into());

        assert_eq!(walked(&now, &earlier), (vec![], vec![]));
        assert!(now == earlier);
    }

    #[test]
    fn past_the_remembered_writes_a_clone_walks_both_maps() {
        let earlier = map((0..2_000).map(|n| (n, format!("entry {n}"))));
        let mut now = earlier.clone();
        for n in 0..(REMEMBERED_WRITES as u32 + 10) {
            now.set(n, format!("changed {n}"));
        }
        now.unset(&1_999);

        let (changed, removed) = walked(&now, &earlier);
        assert_eq!(changed.len(), REMEMBERED_WRITES + 10);
        assert_eq!(removed, vec![1_999]);
        assert_eq!((changed, removed), whole(&now, &earlier));
    }

    #[test]
    fn a_clone_compared_with_a_map_changed_after_it_walks_both() {
        let mut earlier = map((0..10).map(|n| (n, format!("entry {n}"))));
        let mut now = earlier.clone();
        now.set(1, "changed in the clone".into());
        earlier.set(2, "changed in the origin".into());

        assert_eq!(walked(&now, &earlier), (vec![1, 2], vec![]));
        assert_eq!(walked(&now, &earlier), whole(&now, &earlier));
    }

    fn long(value: &String) -> bool {
        value.len() > 7
    }

    fn chosen(map: &PersistentMap<u32, String>, kept: &Selection<u32>, read: &std::cell::Cell<usize>) -> Vec<u32> {
        let found = map.choose(kept, |value| {
            read.set(read.get() + 1);
            long(value)
        });
        found.into_iter().map(|(key, _)| *key).collect()
    }

    #[test]
    fn a_selection_is_read_again_from_the_chosen_entries_and_the_written_ones() {
        let earlier = map((0..100).map(|n| (n, format!("entry {n}"))));
        let kept = earlier.select(&Selection::default(), long);
        let mut now = earlier.clone();
        now.set(3, "long enough".into());
        now.set(50, "short".into());
        now.unset(&60);
        now.set(200, "long and new".into());

        let read = std::cell::Cell::new(0);
        let found = chosen(&now, &kept, &read);
        assert_eq!(found, now.iter().filter(|(_, value)| long(value)).map(|(key, _)| *key).collect::<Vec<_>>());
        assert_eq!(read.get(), 91, "the 89 chosen before still there and the 2 written that were not");

        let after = now.select(&kept, long);
        assert_eq!(chosen(&now, &after, &read), found);
        assert_eq!(chosen(&now.clone(), &after, &read), found);
    }

    #[test]
    fn a_selection_of_another_map_is_not_trusted() {
        let earlier = map((0..100).map(|n| (n, format!("entry {n}"))));
        let kept = earlier.select(&Selection::default(), long);
        let mut middle = earlier.clone();
        middle.set(3, "long enough".into());
        let mut now = middle.clone();
        now.set(4, "long enough".into());

        let read = std::cell::Cell::new(0);
        assert_eq!(chosen(&now, &kept, &read), [3, 4].into_iter().chain(10..100).collect::<Vec<_>>());
        assert_eq!(chosen(&map([(1, "long enough".into())]), &kept, &read), vec![1]);
    }

    #[test]
    fn every_way_of_writing_is_remembered() {
        let earlier = map((0..20).map(|n| (n, format!("entry {n}"))));
        let mut now = earlier.clone();
        now.insert(1, "insert".into());
        now.remove(&2);
        now.get_or_insert_with(3, String::new).push('!');
        now.get_or_insert_with(30, || "made".into());
        now.retain(|key, _| *key != 4);
        now.update_where(|key, _| *key == 5, |_, value| value.push('!'));
        if let Some(value) = now.find_mut(|key, _| *key == 6) {
            value.push('!');
        }
        now.extend([(7, "extended".to_string())]);

        assert_eq!(walked(&now, &earlier), whole(&now, &earlier));
        assert_eq!(walked(&now, &earlier), (vec![1, 3, 5, 6, 7, 30], vec![2, 4]));
    }
}
