use crate::domain::error::DomainError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GlossaryEntry {
    source: String,
    target: String,
    notes: Option<String>,
}

impl GlossaryEntry {
    pub fn new(source: &str, target: &str, notes: Option<&str>) -> Result<Self, DomainError> {
        let source_trimmed = source.trim();
        if source_trimmed.is_empty() {
            return Err(DomainError::EmptyGlossarySource);
        }
        let target_trimmed = target.trim();
        if target_trimmed.is_empty() {
            return Err(DomainError::EmptyGlossaryTarget);
        }
        let notes_owned = notes.and_then(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        });
        Ok(Self {
            source: source_trimmed.to_owned(),
            target: target_trimmed.to_owned(),
            notes: notes_owned,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn notes(&self) -> Option<&str> {
        self.notes.as_deref()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Glossary(Vec<GlossaryEntry>);

impl Glossary {
    pub fn new(entries: Vec<GlossaryEntry>) -> Self {
        Self(entries)
    }

    pub fn entries(&self) -> &[GlossaryEntry] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn push(&mut self, entry: GlossaryEntry) {
        self.0.push(entry);
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.0.len() {
            self.0.remove(index);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn entry_accepts_non_empty_source_and_target() {
        let e = GlossaryEntry::new("ナルト", "Naruto", Some("main char")).unwrap();
        assert_eq!(e.source(), "ナルト");
        assert_eq!(e.target(), "Naruto");
        assert_eq!(e.notes(), Some("main char"));
    }

    #[test]
    fn entry_accepts_none_notes() {
        let e = GlossaryEntry::new("カカシ", "Kakashi", None).unwrap();
        assert_eq!(e.notes(), None);
    }

    #[test]
    fn entry_treats_whitespace_only_notes_as_none() {
        let e = GlossaryEntry::new("X", "Y", Some("   ")).unwrap();
        assert_eq!(e.notes(), None);
    }

    #[test]
    fn entry_trims_fields() {
        let e = GlossaryEntry::new("  X  ", "  Y  ", Some("  n  ")).unwrap();
        assert_eq!(e.source(), "X");
        assert_eq!(e.target(), "Y");
        assert_eq!(e.notes(), Some("n"));
    }

    #[test]
    fn entry_rejects_empty_source() {
        assert_eq!(
            GlossaryEntry::new("", "Naruto", None),
            Err(DomainError::EmptyGlossarySource)
        );
        assert_eq!(
            GlossaryEntry::new("   ", "Naruto", None),
            Err(DomainError::EmptyGlossarySource)
        );
    }

    #[test]
    fn entry_rejects_empty_target() {
        assert_eq!(
            GlossaryEntry::new("ナルト", "", None),
            Err(DomainError::EmptyGlossaryTarget)
        );
        assert_eq!(
            GlossaryEntry::new("ナルト", "   ", None),
            Err(DomainError::EmptyGlossaryTarget)
        );
    }

    #[test]
    fn glossary_default_is_empty() {
        let g = Glossary::default();
        assert!(g.is_empty());
        assert_eq!(g.len(), 0);
        assert!(g.entries().is_empty());
    }

    #[test]
    fn glossary_new_with_entries() {
        let e1 = GlossaryEntry::new("a", "b", None).unwrap();
        let e2 = GlossaryEntry::new("c", "d", Some("note")).unwrap();
        let g = Glossary::new(vec![e1.clone(), e2.clone()]);
        assert_eq!(g.len(), 2);
        assert!(!g.is_empty());
        assert_eq!(g.entries(), &[e1, e2]);
    }

    #[test]
    fn glossary_push_and_remove() {
        let e1 = GlossaryEntry::new("a", "b", None).unwrap();
        let e2 = GlossaryEntry::new("c", "d", None).unwrap();
        let mut g = Glossary::default();
        g.push(e1.clone());
        g.push(e2.clone());
        assert_eq!(g.len(), 2);
        g.remove(0);
        assert_eq!(g.len(), 1);
        assert_eq!(g.entries()[0], e2);
    }

    #[test]
    fn glossary_remove_out_of_bounds_is_noop() {
        let mut g = Glossary::default();
        g.remove(0);
        g.remove(99);
        assert!(g.is_empty());
    }
}
