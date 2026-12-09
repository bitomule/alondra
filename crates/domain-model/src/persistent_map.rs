//! A map whose clones share their entries: copying the domain's state for a command costs what the
//! command changes, not how many tasks, cards and requests the domain holds.
use rpds::RedBlackTreeMapSync;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Borrow;
use std::ops::{Index, RangeBounds};

/// An ordered map that shares what a clone of it holds. Changing an entry copies that entry and
/// the path to it, never the others.
#[derive(Clone)]
pub struct PersistentMap<K: Ord, V>(RedBlackTreeMapSync<K, V>);

impl<K: Ord, V> Default for PersistentMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Ord, V> PersistentMap<K, V> {
    pub fn new() -> Self {
        Self(RedBlackTreeMapSync::new_sync())
    }
    pub fn len(&self) -> usize {
        self.0.size()
    }
    pub fn clear(&mut self) {
        self.0 = RedBlackTreeMapSync::new_sync();
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn get<Q: ?Sized + Ord>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.0.get(key)
    }
    pub fn get_key_value<Q: ?Sized + Ord>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
    {
        self.0.get_key_value(key)
    }
    pub fn contains_key<Q: ?Sized + Ord>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.0.contains_key(key)
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&K, &V)> + ExactSizeIterator {
        self.0.iter()
    }
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &K> + ExactSizeIterator {
        self.0.keys()
    }
    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> + ExactSizeIterator {
        self.0.values()
    }
    pub fn first_key_value(&self) -> Option<(&K, &V)> {
        self.0.first()
    }
    pub fn last_key_value(&self) -> Option<(&K, &V)> {
        self.0.last()
    }
    pub fn range<Q: ?Sized + Ord, R: RangeBounds<Q>>(&self, range: R) -> impl DoubleEndedIterator<Item = (&K, &V)>
    where
        K: Borrow<Q>,
    {
        self.0.range(range)
    }
    /// Whether both maps are the very same one, not equal copies.
    pub fn is_same_as(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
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
                            if new != old {
                                changes.changed.push(key);
                            }
                        }
                    }
                },
            }
        }
    }
}

impl<K: Ord + Clone, V: Clone> PersistentMap<K, V> {
    /// Puts `value` under `key`, whatever it held.
    pub fn set(&mut self, key: K, value: V) {
        self.0.insert_mut(key, value);
    }
    /// Takes `key` out, if the map has it.
    pub fn unset<Q: ?Sized + Ord>(&mut self, key: &Q)
    where
        K: Borrow<Q>,
    {
        if self.0.contains_key(key) {
            self.0.remove_mut(key);
        }
    }
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let replaced = self.0.get(&key).cloned();
        self.0.insert_mut(key, value);
        replaced
    }
    pub fn remove<Q: ?Sized + Ord>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let removed = self.0.get(key).cloned();
        self.0.remove_mut(key);
        removed
    }
    pub fn get_mut<Q: ?Sized + Ord>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        if self.0.contains_key(key) { self.0.get_mut(key) } else { None }
    }
    /// The entry of `key`, made with `make` when the map has none, to change in place.
    pub fn get_or_insert_with(&mut self, key: K, make: impl FnOnce() -> V) -> &mut V {
        if !self.0.contains_key(&key) {
            self.0.insert_mut(key.clone(), make());
        }
        self.0.get_mut(&key).expect("the entry was just found or inserted")
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) {
        let dropped: Vec<K> = self.0.iter().filter(|(key, value)| !keep(key, value)).map(|(key, _)| key.clone()).collect();
        for key in dropped {
            self.0.remove_mut(&key);
        }
    }
    /// Changes the entries `chosen` says, one by one: the others are not copied.
    pub fn update_where(&mut self, mut chosen: impl FnMut(&K, &V) -> bool, mut change: impl FnMut(&K, &mut V)) {
        let keys: Vec<K> = self.0.iter().filter(|(key, value)| chosen(key, value)).map(|(key, _)| key.clone()).collect();
        for key in keys {
            if let Some(value) = self.0.get_mut(&key) {
                change(&key, value);
            }
        }
    }
    /// The first entry `chosen` says, to change in place.
    pub fn find_mut(&mut self, mut chosen: impl FnMut(&K, &V) -> bool) -> Option<&mut V> {
        let key = self.0.iter().find(|(key, value)| chosen(key, value)).map(|(key, _)| key.clone())?;
        self.0.get_mut(&key)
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
            self.0.insert_mut(key, value);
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
        self.0.iter().map(|(key, value)| (key.clone(), value.clone())).collect::<Vec<_>>().into_iter()
    }
}

impl<K: Ord + Clone, V: Clone> PersistentMap<K, V> {
    pub fn into_values(self) -> impl Iterator<Item = V> {
        self.0.values().cloned().collect::<Vec<_>>().into_iter()
    }
}

impl<'a, K: Ord, V> IntoIterator for &'a PersistentMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = Box<dyn DoubleEndedIterator<Item = (&'a K, &'a V)> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.0.iter())
    }
}

impl<K: Ord + Borrow<Q>, Q: ?Sized + Ord, V> Index<&Q> for PersistentMap<K, V> {
    type Output = V;
    fn index(&self, key: &Q) -> &V {
        self.0.get(key).expect("no entry found for key")
    }
}

impl<K: Ord, V: PartialEq> PartialEq for PersistentMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.is_same_as(other) || (self.len() == other.len() && self.iter().zip(other.iter()).all(|(a, b)| a.0 == b.0 && a.1 == b.1))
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
