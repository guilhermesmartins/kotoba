#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DomainError {
    #[error("language code must not be empty")]
    EmptyLanguageCode,
    #[error("language code contains invalid characters: {0:?}")]
    InvalidLanguageCode(String),

    #[error("model name must not be empty")]
    EmptyModelName,

    #[error("hotkey combo must not be empty")]
    EmptyHotkeyCombo,
    #[error("hotkey combo contains an unknown token: {0:?}")]
    UnknownHotkeyToken(String),
    #[error("hotkey combo must have at least one modifier (Cmd/Ctrl/Shift/Alt)")]
    HotkeyMissingModifier,
    #[error("hotkey combo must have exactly one key (got {0})")]
    HotkeyWrongKeyCount(usize),

    #[error("screenshot bytes must not be empty")]
    ScreenshotEmpty,
    #[error("screenshot width must be greater than zero")]
    ScreenshotZeroWidth,
    #[error("screenshot height must be greater than zero")]
    ScreenshotZeroHeight,

    #[error("overlay frame buffer length is {got}, expected {expected} for {width}x{height} RGBA")]
    OverlayFrameWrongSize {
        expected: usize,
        got: usize,
        width: u32,
        height: u32,
    },
    #[error("overlay frame width must be greater than zero")]
    OverlayFrameZeroWidth,
    #[error("overlay frame height must be greater than zero")]
    OverlayFrameZeroHeight,

    #[error("speaker name must not be empty")]
    EmptySpeakerName,
    #[error("speaker name must be at most 64 characters (got {0})")]
    SpeakerNameTooLong(usize),
    #[error("dialogue text must not be empty")]
    EmptyDialogueText,
    #[error("original text must not be empty")]
    EmptyOriginalText,
    #[error("a subtitle must carry at least one translation")]
    EmptyTranslations,
    #[error("at least one target language is required")]
    EmptyTargetLanguages,

    #[error("base URL must not be empty")]
    EmptyBaseUrl,
    #[error("base URL must start with http:// or https:// (got {0:?})")]
    InvalidBaseUrl(String),
    #[error("API key must not be empty")]
    EmptyApiKey,
    #[error("secret service name must not be empty")]
    EmptySecretService,
    #[error("secret account name must not be empty")]
    EmptySecretAccount,

    #[error("process name must not be empty")]
    EmptyProcessName,
    #[error("window title must not be empty")]
    EmptyWindowTitle,
    #[error("game context must have a process name or a window title")]
    GameContextEmpty,

    #[error("deck name must not be empty")]
    EmptyDeckName,
    #[error("a card direction needs two different languages (got {0:?} on both sides)")]
    SameLanguageCardDirection(String),
    #[error("audio clip bytes must not be empty")]
    EmptyAudioClip,

    #[error("glossary entry source must not be empty")]
    EmptyGlossarySource,
    #[error("glossary entry target must not be empty")]
    EmptyGlossaryTarget,
    #[error("monitor name must not be empty")]
    EmptyMonitorName,
    #[error("monitor width and height must both be greater than zero")]
    MonitorDimensionZero,
}
