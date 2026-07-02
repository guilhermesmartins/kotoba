use crate::domain::monitor::{MonitorInfo, MonitorName};
use crate::ports::monitor_registry::{MonitorError, MonitorRegistry};

pub struct XcapMonitorRegistry;

impl XcapMonitorRegistry {
    pub fn new() -> Self {
        Self
    }
}

impl Default for XcapMonitorRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl MonitorRegistry for XcapMonitorRegistry {
    fn enumerate(&self) -> Result<Vec<MonitorInfo>, MonitorError> {
        let monitors = xcap::Monitor::all()
            .map_err(|e| MonitorError::Backend(format!("monitor enumeration: {e}")))?;
        let mut out = Vec::with_capacity(monitors.len());
        for m in monitors {
            let id = m
                .id()
                .map_err(|e| MonitorError::Backend(format!("monitor id: {e}")))?;
            let raw_name = m
                .name()
                .map_err(|e| MonitorError::Backend(format!("monitor name: {e}")))?;
            let name = match MonitorName::new(&raw_name) {
                Ok(n) => n,
                Err(_) => MonitorName::new(&format!("monitor-{id}")).map_err(|e| {
                    MonitorError::Backend(format!("synthesise fallback monitor name: {e}"))
                })?,
            };
            let width = m
                .width()
                .map_err(|e| MonitorError::Backend(format!("monitor width: {e}")))?;
            let height = m
                .height()
                .map_err(|e| MonitorError::Backend(format!("monitor height: {e}")))?;
            let is_primary = m
                .is_primary()
                .map_err(|e| MonitorError::Backend(format!("monitor is_primary: {e}")))?;
            let refresh_rate = m.frequency().ok().map(|hz| hz.round() as u32);
            let info = MonitorInfo::new(id, name, width, height, is_primary, refresh_rate)
                .map_err(|e| MonitorError::Backend(format!("monitor info: {e}")))?;
            out.push(info);
        }
        Ok(out)
    }
}
