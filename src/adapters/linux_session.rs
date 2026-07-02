// Detect the Linux display session at runtime so the composition root can
// pick a Wayland-aware adapter (when built with `--features wayland`) and
// otherwise fall back to the X11 adapters.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxSessionKind {
    Wayland,
    X11,
    Unknown,
}

pub fn detect_session_kind() -> LinuxSessionKind {
    match std::env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("wayland") => LinuxSessionKind::Wayland,
        Ok("x11") => LinuxSessionKind::X11,
        Ok(_) | Err(_) => LinuxSessionKind::Unknown,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn detect_returns_a_known_variant() {
        // The exact variant depends on the runtime environment of this
        // particular test invocation; we only assert that the function does
        // not panic and yields one of the enum values defined by the type.
        let kind = detect_session_kind();
        match kind {
            LinuxSessionKind::Wayland | LinuxSessionKind::X11 | LinuxSessionKind::Unknown => {}
        }
    }
}
