//! Small entry-bounded LRU caches. Entries in use by a caller remain owned by
//! that caller; eviction releases the cache's reference before new compilation.
use std::collections::VecDeque;
#[derive(Debug)]
pub(super) struct Lru<K, V, const LIMIT: usize> {
    entries: VecDeque<(K, V)>,
}
impl<K, V, const LIMIT: usize> Default for Lru<K, V, LIMIT> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }
}
impl<K: Eq, V: Clone, const LIMIT: usize> Lru<K, V, LIMIT> {
    pub fn get(&mut self, key: &K) -> Option<V> {
        let index = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(index)?;
        let value = entry.1.clone();
        self.entries.push_back(entry);
        Some(value)
    }
    pub fn make_room(&mut self) {
        assert!(
            LIMIT > 0,
            "cache capacity is a nonzero compile-time constant"
        );
        if self.entries.len() >= LIMIT {
            self.entries.pop_front();
        }
    }
    pub fn insert(&mut self, key: K, value: V) {
        if let Some(index) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.remove(index);
        }
        self.make_room();
        self.entries.push_back((key, value));
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    #[cfg(test)]
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|(_, v)| v)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hits_promote_and_eviction_releases_the_least_recent_entry() {
        use std::sync::Arc;
        let mut cache = Lru::<u32, Arc<u32>, 2>::default();
        let a = Arc::new(1);
        let b = Arc::new(2);
        cache.insert(1, a.clone());
        cache.insert(2, b.clone());
        assert_eq!(cache.get(&1), Some(a.clone()));
        cache.make_room();
        assert_eq!(Arc::strong_count(&b), 1);
        assert_eq!(Arc::strong_count(&a), 2);
        cache.insert(3, Arc::new(3));
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&2).is_none());
        assert_eq!(cache.get(&1), Some(a));
    }
}
