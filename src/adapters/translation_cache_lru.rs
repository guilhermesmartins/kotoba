use std::collections::{HashMap, VecDeque};
use std::num::NonZeroUsize;

use parking_lot::Mutex;

use crate::domain::subtitle::Subtitle;
use crate::domain::translation_key::TranslationKey;
use crate::ports::translation_cache::TranslationCache;

/// Bounded in-memory cache of recent translations, evicting whatever was
/// touched longest ago. A playthrough revisits the same lines constantly, so
/// even a small cache pays for itself; the bound keeps a long session from
/// growing without limit.
pub struct LruTranslationCache {
    capacity: NonZeroUsize,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    entries: HashMap<String, Subtitle>,
    /// Least-recently-used first.
    order: VecDeque<String>,
}

impl std::fmt::Debug for LruTranslationCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LruTranslationCache")
            .field("capacity", &self.capacity)
            .field("len", &self.inner.lock().entries.len())
            .finish()
    }
}

impl LruTranslationCache {
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self {
            capacity,
            inner: Mutex::new(Inner::default()),
        }
    }

    pub fn len(&self) -> usize {
        self.inner.lock().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn touch(order: &mut VecDeque<String>, key: &str) {
    if let Some(pos) = order.iter().position(|k| k == key) {
        order.remove(pos);
    }
    order.push_back(key.to_owned());
}

impl TranslationCache for LruTranslationCache {
    fn get(&self, key: &TranslationKey) -> Option<Subtitle> {
        let mut inner = self.inner.lock();
        let hit = inner.entries.get(key.as_str()).cloned()?;
        touch(&mut inner.order, key.as_str());
        Some(hit)
    }

    fn put(&self, key: &TranslationKey, subtitle: Subtitle) {
        let mut inner = self.inner.lock();
        inner.entries.insert(key.as_str().to_owned(), subtitle);
        touch(&mut inner.order, key.as_str());
        while inner.entries.len() > self.capacity.get() {
            let Some(oldest) = inner.order.pop_front() else {
                break;
            };
            inner.entries.remove(&oldest);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::domain::language::LanguageCode;
    use crate::domain::subtitle::{DialogueText, TranslatedLine, Translations};

    fn cache(capacity: usize) -> LruTranslationCache {
        LruTranslationCache::new(NonZeroUsize::new(capacity).unwrap())
    }

    fn key(text: &str) -> TranslationKey {
        TranslationKey::new(text, &[LanguageCode::english()])
    }

    fn subtitle(text: &str) -> Subtitle {
        Subtitle::builder()
            .translations(Translations::single(TranslatedLine::new(
                LanguageCode::english(),
                DialogueText::new(text).unwrap(),
            )))
            .build()
    }

    #[test]
    fn a_stored_line_comes_back() {
        let c = cache(4);
        c.put(&key("ふう"), subtitle("Phew"));
        assert_eq!(c.get(&key("ふう")).unwrap().dialogue().as_str(), "Phew");
    }

    #[test]
    fn an_unknown_line_misses() {
        let c = cache(4);
        c.put(&key("ふう"), subtitle("Phew"));
        assert!(c.get(&key("やれやれ")).is_none());
    }

    #[test]
    fn the_cache_never_grows_past_its_capacity() {
        let c = cache(2);
        c.put(&key("one"), subtitle("One"));
        c.put(&key("two"), subtitle("Two"));
        c.put(&key("three"), subtitle("Three"));
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn the_least_recently_used_line_is_the_one_evicted() {
        let c = cache(2);
        c.put(&key("one"), subtitle("One"));
        c.put(&key("two"), subtitle("Two"));
        // Reading "one" makes "two" the stale one.
        assert!(c.get(&key("one")).is_some());
        c.put(&key("three"), subtitle("Three"));
        assert!(c.get(&key("one")).is_some());
        assert!(c.get(&key("two")).is_none());
        assert!(c.get(&key("three")).is_some());
    }

    #[test]
    fn restoring_a_line_replaces_rather_than_duplicates() {
        let c = cache(2);
        c.put(&key("one"), subtitle("One"));
        c.put(&key("one"), subtitle("Uno"));
        assert_eq!(c.len(), 1);
        assert_eq!(c.get(&key("one")).unwrap().dialogue().as_str(), "Uno");
    }
}
