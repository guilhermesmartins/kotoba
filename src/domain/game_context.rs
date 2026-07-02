use crate::domain::error::DomainError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProcessName(String);

impl ProcessName {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyProcessName);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WindowTitle(String);

impl WindowTitle {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyWindowTitle);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameContext {
    process: Option<ProcessName>,
    title: Option<WindowTitle>,
}

impl GameContext {
    pub fn new(
        process: Option<ProcessName>,
        title: Option<WindowTitle>,
    ) -> Result<Self, DomainError> {
        if process.is_none() && title.is_none() {
            return Err(DomainError::GameContextEmpty);
        }
        Ok(Self { process, title })
    }

    pub fn process(&self) -> Option<&ProcessName> {
        self.process.as_ref()
    }

    pub fn title(&self) -> Option<&WindowTitle> {
        self.title.as_ref()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn accepts_process_only() {
        let c = GameContext::new(Some(ProcessName::new("ed8_4.exe").unwrap()), None).unwrap();
        assert_eq!(c.process().unwrap().as_str(), "ed8_4.exe");
        assert!(c.title().is_none());
    }

    #[test]
    fn accepts_title_only() {
        let c = GameContext::new(
            None,
            Some(WindowTitle::new("Trails into Reverie").unwrap()),
        )
        .unwrap();
        assert!(c.process().is_none());
        assert_eq!(c.title().unwrap().as_str(), "Trails into Reverie");
    }

    #[test]
    fn rejects_both_absent() {
        assert_eq!(GameContext::new(None, None), Err(DomainError::GameContextEmpty));
    }

    #[test]
    fn process_name_rejects_empty() {
        assert_eq!(ProcessName::new(" "), Err(DomainError::EmptyProcessName));
    }

    #[test]
    fn window_title_rejects_empty() {
        assert_eq!(WindowTitle::new(""), Err(DomainError::EmptyWindowTitle));
    }
}
