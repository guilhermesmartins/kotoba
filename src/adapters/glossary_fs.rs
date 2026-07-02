use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::domain::glossary::{Glossary, GlossaryEntry};
use crate::ports::glossary_store::{GlossaryError, GlossaryStore};

pub struct FsGlossaryStore {
    path: PathBuf,
}

impl FsGlossaryStore {
    pub fn at_path(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn at_project_dirs() -> Result<Self, GlossaryError> {
        let dirs = directories::ProjectDirs::from("dev", "user", "kotoba")
            .ok_or_else(|| GlossaryError::Io("no project config dir".to_owned()))?;
        Ok(Self {
            path: dirs.config_dir().join("glossary.json"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[async_trait]
impl GlossaryStore for FsGlossaryStore {
    async fn load(&self) -> Result<Glossary, GlossaryError> {
        let bytes = match tokio::fs::read(&self.path).await {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Glossary::default()),
            Err(e) => {
                return Err(GlossaryError::Io(format!(
                    "read {}: {e}",
                    self.path.display()
                )));
            }
        };
        let json: GlossaryJson =
            serde_json::from_slice(&bytes).map_err(|e| GlossaryError::Decode(format!("{e}")))?;
        json.into_domain()
    }

    async fn save(&self, glossary: &Glossary) -> Result<(), GlossaryError> {
        if let Some(parent) = self.path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| GlossaryError::Io(format!("mkdir {}: {e}", parent.display())))?;
        }
        let bytes = serde_json::to_vec_pretty(&GlossaryJson::from_domain(glossary))
            .map_err(|e| GlossaryError::Decode(format!("encode: {e}")))?;
        tokio::fs::write(&self.path, bytes)
            .await
            .map_err(|e| GlossaryError::Io(format!("write {}: {e}", self.path.display())))?;
        Ok(())
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct GlossaryJson {
    #[serde(default)]
    entries: Vec<EntryJson>,
}

#[derive(Debug, Serialize, Deserialize)]
struct EntryJson {
    source: String,
    target: String,
    #[serde(default)]
    notes: Option<String>,
}

impl GlossaryJson {
    fn from_domain(glossary: &Glossary) -> Self {
        Self {
            entries: glossary
                .entries()
                .iter()
                .map(|e| EntryJson {
                    source: e.source().to_owned(),
                    target: e.target().to_owned(),
                    notes: e.notes().map(str::to_owned),
                })
                .collect(),
        }
    }

    fn into_domain(self) -> Result<Glossary, GlossaryError> {
        let mut entries = Vec::with_capacity(self.entries.len());
        for e in self.entries {
            let entry = GlossaryEntry::new(&e.source, &e.target, e.notes.as_deref())?;
            entries.push(entry);
        }
        Ok(Glossary::new(entries))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn missing_file_returns_empty_glossary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("glossary.json");
        let store = FsGlossaryStore::at_path(path);
        let loaded = store.load().await.unwrap();
        assert!(loaded.is_empty());
    }

    #[tokio::test]
    async fn save_then_load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("glossary.json");
        let store = FsGlossaryStore::at_path(path);
        let original = Glossary::new(vec![
            GlossaryEntry::new("ナルト", "Naruto", Some("main char")).unwrap(),
            GlossaryEntry::new("カカシ先生", "Kakashi-sensei", None).unwrap(),
        ]);
        store.save(&original).await.unwrap();
        let loaded = store.load().await.unwrap();
        assert_eq!(loaded, original);
    }

    #[tokio::test]
    async fn save_creates_nested_directories() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a/b/c/glossary.json");
        let store = FsGlossaryStore::at_path(nested.clone());
        store.save(&Glossary::default()).await.unwrap();
        assert!(nested.exists());
    }

    #[tokio::test]
    async fn empty_entries_array_decodes_to_empty_glossary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("glossary.json");
        tokio::fs::write(&path, br#"{"entries": []}"#).await.unwrap();
        let store = FsGlossaryStore::at_path(path);
        let loaded = store.load().await.unwrap();
        assert!(loaded.is_empty());
    }

    #[tokio::test]
    async fn missing_entries_field_decodes_to_empty_glossary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("glossary.json");
        tokio::fs::write(&path, br#"{}"#).await.unwrap();
        let store = FsGlossaryStore::at_path(path);
        let loaded = store.load().await.unwrap();
        assert!(loaded.is_empty());
    }

    #[tokio::test]
    async fn invalid_entry_yields_validation_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("glossary.json");
        tokio::fs::write(
            &path,
            br#"{"entries": [{"source": "", "target": "Naruto"}]}"#,
        )
        .await
        .unwrap();
        let store = FsGlossaryStore::at_path(path);
        let err = store.load().await.unwrap_err();
        assert!(matches!(err, GlossaryError::Validation(_)), "got {err:?}");
    }
}
