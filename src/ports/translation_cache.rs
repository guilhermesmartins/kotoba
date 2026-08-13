use crate::domain::subtitle::Subtitle;
use crate::domain::translation_key::TranslationKey;

/// Remembers what a line was translated to, so a dialogue that comes back —
/// a re-read, a revisited scene, a menu description — costs nothing.
///
/// Sync on purpose: an implementation that has to await is a network call,
/// and a cache that makes network calls is not saving anything.
pub trait TranslationCache: Send + Sync {
    fn get(&self, key: &TranslationKey) -> Option<Subtitle>;
    fn put(&self, key: &TranslationKey, subtitle: Subtitle);
}
