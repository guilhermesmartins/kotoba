use crate::domain::monitor::{MonitorInfo, MonitorSelection};

#[derive(Debug, Clone, thiserror::Error)]
pub enum MonitorError {
    #[error("monitor selection not found: {0}")]
    NotFound(String),
    #[error("monitor backend: {0}")]
    Backend(String),
}

pub trait MonitorRegistry: Send + Sync {
    fn enumerate(&self) -> Result<Vec<MonitorInfo>, MonitorError>;

    /// Resolve a `MonitorSelection` against the current monitor list.
    /// Returns the matching `MonitorInfo`, or `MonitorError::NotFound` if a
    /// `ByIndex` / `ByName` selection doesn't match anything currently
    /// connected. For `Primary`, returns the first monitor with
    /// `is_primary == true`; if none have that flag the first enumerated
    /// monitor wins.
    fn resolve(&self, selection: &MonitorSelection) -> Result<MonitorInfo, MonitorError> {
        let monitors = self.enumerate()?;
        if monitors.is_empty() {
            return Err(MonitorError::NotFound(format!(
                "no monitors available for selection: {selection:?}"
            )));
        }
        match selection {
            MonitorSelection::Primary => {
                if let Some(m) = monitors.iter().find(|m| m.is_primary()) {
                    return Ok(m.clone());
                }
                monitors.into_iter().next().ok_or_else(|| {
                    MonitorError::NotFound("no monitors enumerated for Primary".into())
                })
            }
            MonitorSelection::ByIndex(idx) => {
                let i = *idx as usize;
                monitors.get(i).cloned().ok_or_else(|| {
                    MonitorError::NotFound(format!(
                        "ByIndex({idx}): only {n} monitors available",
                        n = monitors.len()
                    ))
                })
            }
            MonitorSelection::ByName(name) => monitors
                .iter()
                .find(|m| m.name().as_str() == name.as_str())
                .cloned()
                .ok_or_else(|| {
                    MonitorError::NotFound(format!("ByName({:?}): no match", name.as_str()))
                }),
        }
    }
}
