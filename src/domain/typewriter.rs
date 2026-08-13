use std::time::Duration;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum TypewriterSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
    Immediate,
}

impl TypewriterSpeed {
    pub fn ms_per_char(self) -> u64 {
        match self {
            Self::Slow => 30,
            Self::Normal => 20,
            Self::Fast => 10,
            Self::Immediate => 0,
        }
    }

    pub fn cycled(self) -> Self {
        match self {
            Self::Slow => Self::Normal,
            Self::Normal => Self::Fast,
            Self::Fast => Self::Immediate,
            Self::Immediate => Self::Slow,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RevealProgress(usize);

impl RevealProgress {
    pub fn new(revealed_chars: usize) -> Self {
        Self(revealed_chars)
    }

    pub fn get(&self) -> usize {
        self.0
    }
}

#[derive(Debug, Clone)]
pub struct Typewriter {
    target: String,
    target_chars: usize,
    revealed: usize,
    speed: TypewriterSpeed,
    carry_ms: u64,
    finalized: bool,
}

impl Typewriter {
    pub fn start(speed: TypewriterSpeed) -> Self {
        Self {
            target: String::new(),
            target_chars: 0,
            revealed: 0,
            speed,
            carry_ms: 0,
            finalized: false,
        }
    }

    pub fn feed(&mut self, translation_so_far: &str) {
        self.target = translation_so_far.to_owned();
        self.target_chars = self.target.chars().count();
        self.revealed = self.revealed.min(self.target_chars);
    }

    pub fn replace(&mut self, new_text: &str) {
        self.target = new_text.to_owned();
        self.target_chars = self.target.chars().count();
        self.revealed = 0;
        self.carry_ms = 0;
        self.finalized = false;
    }

    pub fn finalize(&mut self) {
        self.finalized = true;
    }

    pub fn advance(&mut self, elapsed: Duration) -> RevealProgress {
        match self.speed {
            TypewriterSpeed::Immediate => {
                self.revealed = self.target_chars;
            }
            TypewriterSpeed::Slow | TypewriterSpeed::Normal | TypewriterSpeed::Fast => {
                let ms_per_char = self.speed.ms_per_char();
                let total_ms = self.carry_ms.saturating_add(elapsed.as_millis() as u64);
                let new_chars = (total_ms / ms_per_char) as usize;
                self.carry_ms = total_ms % ms_per_char;
                self.revealed = self
                    .revealed
                    .saturating_add(new_chars)
                    .min(self.target_chars);
            }
        }
        self.progress()
    }

    pub fn progress(&self) -> RevealProgress {
        RevealProgress::new(self.revealed)
    }

    pub fn target_text(&self) -> &str {
        &self.target
    }

    pub fn speed(&self) -> TypewriterSpeed {
        self.speed
    }

    pub fn is_finalized(&self) -> bool {
        self.finalized
    }

    pub fn is_complete(&self) -> bool {
        self.finalized && self.revealed == self.target_chars
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn speed_delays_match_hajimari() {
        assert_eq!(TypewriterSpeed::Slow.ms_per_char(), 30);
        assert_eq!(TypewriterSpeed::Normal.ms_per_char(), 20);
        assert_eq!(TypewriterSpeed::Fast.ms_per_char(), 10);
        assert_eq!(TypewriterSpeed::Immediate.ms_per_char(), 0);
    }

    #[test]
    fn speed_cycles_and_wraps() {
        let s = TypewriterSpeed::Slow;
        assert_eq!(s.cycled(), TypewriterSpeed::Normal);
        assert_eq!(s.cycled().cycled(), TypewriterSpeed::Fast);
        assert_eq!(s.cycled().cycled().cycled(), TypewriterSpeed::Immediate);
        assert_eq!(s.cycled().cycled().cycled().cycled(), TypewriterSpeed::Slow);
    }

    #[test]
    fn default_speed_is_normal() {
        assert_eq!(TypewriterSpeed::default(), TypewriterSpeed::Normal);
    }

    #[test]
    fn advance_reveals_at_speed() {
        let mut t = Typewriter::start(TypewriterSpeed::Fast);
        t.feed("Hello, world!");
        t.finalize();
        let p = t.advance(Duration::from_millis(60));
        assert_eq!(p.get(), 6);
    }

    #[test]
    fn advance_clamps_to_target() {
        let mut t = Typewriter::start(TypewriterSpeed::Fast);
        t.feed("Hi");
        t.finalize();
        let p = t.advance(Duration::from_millis(5000));
        assert_eq!(p.get(), 2);
        assert!(t.is_complete());
    }

    #[test]
    fn carry_accumulates_sub_char_elapsed() {
        let mut t = Typewriter::start(TypewriterSpeed::Slow);
        t.feed("Hello");
        t.finalize();
        assert_eq!(t.advance(Duration::from_millis(10)).get(), 0);
        assert_eq!(t.advance(Duration::from_millis(10)).get(), 0);
        assert_eq!(t.advance(Duration::from_millis(10)).get(), 1);
    }

    #[test]
    fn immediate_reveals_all_received() {
        let mut t = Typewriter::start(TypewriterSpeed::Immediate);
        t.feed("Hello, world!");
        let p = t.advance(Duration::ZERO);
        assert_eq!(p.get(), 13);
        assert!(!t.is_complete());
        t.finalize();
        assert!(t.is_complete());
    }

    #[test]
    fn reveal_never_outruns_stream() {
        let mut t = Typewriter::start(TypewriterSpeed::Fast);
        t.feed("Hel");
        assert_eq!(t.advance(Duration::from_millis(500)).get(), 3);
        assert!(!t.is_complete());
        t.feed("Hello");
        assert_eq!(t.advance(Duration::from_millis(500)).get(), 5);
    }

    #[test]
    fn feed_shrinking_clamps_revealed() {
        let mut t = Typewriter::start(TypewriterSpeed::Fast);
        t.feed("Hello");
        t.advance(Duration::from_millis(50));
        t.feed("Hi");
        assert_eq!(t.progress().get(), 2);
    }

    #[test]
    fn replace_resets_everything() {
        let mut t = Typewriter::start(TypewriterSpeed::Fast);
        t.feed("Hello, world!");
        t.finalize();
        t.advance(Duration::from_millis(60));
        t.replace("Bye");
        assert_eq!(t.progress().get(), 0);
        assert!(!t.is_complete());
        assert_eq!(t.target_text(), "Bye");
        t.finalize();
        t.advance(Duration::from_millis(30));
        assert_eq!(t.progress().get(), 3);
        assert!(t.is_complete());
    }

    #[test]
    fn counts_multibyte_chars_not_bytes() {
        let mut t = Typewriter::start(TypewriterSpeed::Fast);
        t.feed("こんにちは");
        t.finalize();
        let p = t.advance(Duration::from_millis(30));
        assert_eq!(p.get(), 3);
    }

    #[test]
    fn empty_typewriter_with_finalized_stream_is_complete() {
        let mut t = Typewriter::start(TypewriterSpeed::Normal);
        t.finalize();
        assert!(t.is_complete());
        assert_eq!(t.progress().get(), 0);
    }
}
