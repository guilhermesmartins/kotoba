use crate::domain::error::DomainError;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MonitorSelection {
    #[default]
    Primary,
    ByIndex(u32),
    ByName(MonitorName),
}

impl MonitorSelection {
    pub fn primary() -> Self {
        Self::Primary
    }

    pub fn by_index(index: u32) -> Self {
        Self::ByIndex(index)
    }

    pub fn by_name(name: &str) -> Result<Self, DomainError> {
        Ok(Self::ByName(MonitorName::new(name)?))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorName(String);

impl MonitorName {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyMonitorName);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    id: u32,
    name: MonitorName,
    width: u32,
    height: u32,
    is_primary: bool,
    refresh_rate: Option<u32>,
}

impl MonitorInfo {
    pub fn new(
        id: u32,
        name: MonitorName,
        width: u32,
        height: u32,
        is_primary: bool,
        refresh_rate: Option<u32>,
    ) -> Result<Self, DomainError> {
        if width == 0 || height == 0 {
            return Err(DomainError::MonitorDimensionZero);
        }
        Ok(Self {
            id,
            name,
            width,
            height,
            is_primary,
            refresh_rate,
        })
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn name(&self) -> &MonitorName {
        &self.name
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn is_primary(&self) -> bool {
        self.is_primary
    }

    pub fn refresh_rate(&self) -> Option<u32> {
        self.refresh_rate
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn primary_is_default() {
        assert_eq!(MonitorSelection::default(), MonitorSelection::Primary);
        assert_eq!(MonitorSelection::primary(), MonitorSelection::Primary);
    }

    #[test]
    fn by_index_constructor_round_trips() {
        let s = MonitorSelection::by_index(2);
        assert_eq!(s, MonitorSelection::ByIndex(2));
    }

    #[test]
    fn by_name_accepts_trimmed_non_empty() {
        let s = MonitorSelection::by_name("  DELL U2723QE  ").unwrap();
        match s {
            MonitorSelection::ByName(n) => assert_eq!(n.as_str(), "DELL U2723QE"),
            MonitorSelection::Primary | MonitorSelection::ByIndex(_) => {
                panic!("expected ByName variant")
            }
        }
    }

    #[test]
    fn by_name_rejects_empty_and_whitespace() {
        assert_eq!(
            MonitorSelection::by_name(""),
            Err(DomainError::EmptyMonitorName)
        );
        assert_eq!(
            MonitorSelection::by_name("   "),
            Err(DomainError::EmptyMonitorName)
        );
    }

    #[test]
    fn monitor_name_smart_constructor_validates() {
        assert!(MonitorName::new("ASUS PG279Q").is_ok());
        assert_eq!(MonitorName::new(""), Err(DomainError::EmptyMonitorName));
    }

    #[test]
    fn monitor_info_accepts_non_zero_dimensions() {
        let info = MonitorInfo::new(
            0,
            MonitorName::new("Primary").unwrap(),
            1920,
            1080,
            true,
            Some(60),
        )
        .unwrap();
        assert_eq!(info.id(), 0);
        assert_eq!(info.name().as_str(), "Primary");
        assert_eq!(info.width(), 1920);
        assert_eq!(info.height(), 1080);
        assert!(info.is_primary());
        assert_eq!(info.refresh_rate(), Some(60));
    }

    #[test]
    fn monitor_info_rejects_zero_width() {
        assert_eq!(
            MonitorInfo::new(
                0,
                MonitorName::new("X").unwrap(),
                0,
                1080,
                false,
                None
            ),
            Err(DomainError::MonitorDimensionZero)
        );
    }

    #[test]
    fn monitor_info_rejects_zero_height() {
        assert_eq!(
            MonitorInfo::new(
                0,
                MonitorName::new("X").unwrap(),
                1920,
                0,
                false,
                None
            ),
            Err(DomainError::MonitorDimensionZero)
        );
    }
}
