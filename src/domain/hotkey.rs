use crate::domain::error::DomainError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub cmd: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Modifiers {
    pub fn any(&self) -> bool {
        self.cmd || self.ctrl || self.shift || self.alt
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Code {
    Letter(char),
    Digit(u8),
    Function(u8),
    Escape,
    Space,
    Enter,
    Tab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HotkeyCombo {
    modifiers: Modifiers,
    code: Code,
}

impl HotkeyCombo {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyHotkeyCombo);
        }

        let mut modifiers = Modifiers::default();
        let mut codes: Vec<Code> = Vec::new();

        for token in trimmed.split('+') {
            let t = token.trim();
            if t.is_empty() {
                return Err(DomainError::UnknownHotkeyToken(token.to_owned()));
            }
            match classify(t) {
                Token::Cmd => modifiers.cmd = true,
                Token::Ctrl => modifiers.ctrl = true,
                Token::Shift => modifiers.shift = true,
                Token::Alt => modifiers.alt = true,
                Token::Code(c) => codes.push(c),
                Token::Unknown => return Err(DomainError::UnknownHotkeyToken(t.to_owned())),
            }
        }

        if !modifiers.any() {
            return Err(DomainError::HotkeyMissingModifier);
        }
        if codes.len() != 1 {
            return Err(DomainError::HotkeyWrongKeyCount(codes.len()));
        }

        let code = match codes.first() {
            Some(c) => *c,
            None => return Err(DomainError::HotkeyWrongKeyCount(0)),
        };

        Ok(Self { modifiers, code })
    }

    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    pub fn code(&self) -> Code {
        self.code
    }
}

impl std::fmt::Display for HotkeyCombo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut parts: Vec<String> = Vec::new();
        if self.modifiers.cmd {
            parts.push("Cmd".into());
        }
        if self.modifiers.ctrl {
            parts.push("Ctrl".into());
        }
        if self.modifiers.shift {
            parts.push("Shift".into());
        }
        if self.modifiers.alt {
            parts.push("Alt".into());
        }
        let code = match self.code {
            Code::Letter(c) => c.to_string(),
            Code::Digit(n) => n.to_string(),
            Code::Function(n) => format!("F{n}"),
            Code::Escape => "Escape".into(),
            Code::Space => "Space".into(),
            Code::Enter => "Enter".into(),
            Code::Tab => "Tab".into(),
        };
        parts.push(code);
        f.write_str(&parts.join("+"))
    }
}

enum Token {
    Cmd,
    Ctrl,
    Shift,
    Alt,
    Code(Code),
    Unknown,
}

fn classify(token: &str) -> Token {
    let lower = token.to_ascii_lowercase();
    match lower.as_str() {
        "cmd" | "command" | "super" | "meta" | "win" => Token::Cmd,
        "ctrl" | "control" => Token::Ctrl,
        "shift" => Token::Shift,
        "alt" | "option" | "opt" => Token::Alt,
        "escape" | "esc" => Token::Code(Code::Escape),
        "space" => Token::Code(Code::Space),
        "enter" | "return" => Token::Code(Code::Enter),
        "tab" => Token::Code(Code::Tab),
        s if s.len() == 1 => classify_single_char(s),
        s if s.starts_with('f') && s.len() <= 3 => classify_function_key(s),
        _ => Token::Unknown,
    }
}

fn classify_single_char(s: &str) -> Token {
    let Some(c) = s.chars().next() else {
        return Token::Unknown;
    };
    if c.is_ascii_alphabetic() {
        Token::Code(Code::Letter(c.to_ascii_uppercase()))
    } else if c.is_ascii_digit() {
        let digit = c.to_digit(10).map(|d| d as u8);
        match digit {
            Some(d) => Token::Code(Code::Digit(d)),
            None => Token::Unknown,
        }
    } else {
        Token::Unknown
    }
}

fn classify_function_key(s: &str) -> Token {
    let rest = &s[1..];
    let n: Result<u8, _> = rest.parse();
    match n {
        Ok(n) if (1..=24).contains(&n) => Token::Code(Code::Function(n)),
        _ => Token::Unknown,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn parses_cmd_shift_t() {
        let h = HotkeyCombo::parse("Cmd+Shift+T").unwrap();
        assert!(h.modifiers().cmd);
        assert!(h.modifiers().shift);
        assert!(!h.modifiers().ctrl);
        assert_eq!(h.code(), Code::Letter('T'));
    }

    #[test]
    fn parses_ctrl_alt_m() {
        let h = HotkeyCombo::parse("Ctrl+Alt+M").unwrap();
        assert!(h.modifiers().ctrl);
        assert!(h.modifiers().alt);
        assert_eq!(h.code(), Code::Letter('M'));
    }

    #[test]
    fn parses_function_key() {
        let h = HotkeyCombo::parse("Ctrl+Shift+F12").unwrap();
        assert_eq!(h.code(), Code::Function(12));
    }

    #[test]
    fn parses_escape() {
        let h = HotkeyCombo::parse("Cmd+Shift+Escape").unwrap();
        assert_eq!(h.code(), Code::Escape);
    }

    #[test]
    fn parses_digit() {
        let h = HotkeyCombo::parse("Ctrl+Shift+5").unwrap();
        assert_eq!(h.code(), Code::Digit(5));
    }

    #[test]
    fn accepts_synonyms() {
        let h = HotkeyCombo::parse("Command+Option+Return").unwrap();
        assert!(h.modifiers().cmd);
        assert!(h.modifiers().alt);
        assert_eq!(h.code(), Code::Enter);
    }

    #[test]
    fn rejects_empty() {
        assert_eq!(HotkeyCombo::parse(""), Err(DomainError::EmptyHotkeyCombo));
    }

    #[test]
    fn rejects_no_modifier() {
        assert_eq!(
            HotkeyCombo::parse("T"),
            Err(DomainError::HotkeyMissingModifier)
        );
    }

    #[test]
    fn rejects_modifier_only() {
        assert!(matches!(
            HotkeyCombo::parse("Cmd+Shift"),
            Err(DomainError::HotkeyWrongKeyCount(0))
        ));
    }

    #[test]
    fn rejects_two_keys() {
        assert!(matches!(
            HotkeyCombo::parse("Cmd+T+M"),
            Err(DomainError::HotkeyWrongKeyCount(2))
        ));
    }

    #[test]
    fn rejects_unknown_token() {
        assert!(matches!(
            HotkeyCombo::parse("Garbage+T"),
            Err(DomainError::UnknownHotkeyToken(_))
        ));
    }

    #[test]
    fn case_insensitive() {
        let a = HotkeyCombo::parse("cmd+shift+t").unwrap();
        let b = HotkeyCombo::parse("CMD+SHIFT+T").unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn display_round_trips_parse() {
        let original = HotkeyCombo::parse("Cmd+Shift+T").unwrap();
        let displayed = format!("{original}");
        let reparsed = HotkeyCombo::parse(&displayed).unwrap();
        assert_eq!(original, reparsed);
    }

    #[test]
    fn display_with_function_key() {
        let h = HotkeyCombo::parse("Ctrl+F12").unwrap();
        assert_eq!(format!("{h}"), "Ctrl+F12");
    }
}
