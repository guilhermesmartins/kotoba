use std::path::PathBuf;

use clap::Parser;

#[derive(Debug, Clone, Parser)]
#[command(
    name = "kotoba",
    version,
    about = "Always-on AI screen-translation subtitle overlay"
)]
pub struct Cli {
    /// Path to a TTF font covering target-language glyphs.
    #[arg(long, env = "KOTOBA_FONT")]
    pub font: Option<PathBuf>,

    /// Translation provider: openai | openrouter (default: openai).
    #[arg(long, env = "KOTOBA_PROVIDER")]
    pub provider: Option<String>,

    /// Override the provider base URL (default per provider:
    /// https://api.openai.com/v1 or https://openrouter.ai/api/v1).
    #[arg(long, env = "KOTOBA_BASE_URL")]
    pub base_url: Option<String>,

    /// Override the model (default per provider: gpt-4.1-mini / openai/gpt-4.1-mini).
    #[arg(long, env = "KOTOBA_MODEL")]
    pub model: Option<String>,

    /// Override the target language code, or a comma-separated list for
    /// several at once (default: en). The first language leads the band and
    /// is the one the typewriter reveals: `--language en,ru`.
    #[arg(long, env = "KOTOBA_LANGUAGE")]
    pub language: Option<String>,

    /// Override the source language hint passed to on-device OCR (default: ja).
    /// This is the script being read on screen, not the language we translate
    /// into.
    #[arg(long, env = "KOTOBA_SOURCE_LANGUAGE")]
    pub source_language: Option<String>,

    /// Typewriter reveal speed: slow | normal | fast | immediate.
    #[arg(long, env = "KOTOBA_REVEAL_SPEED")]
    pub reveal_speed: Option<String>,

    /// Show the original-language line under the translation (default:
    /// false). The source text is still on screen behind the band, so this is
    /// usually duplication; pass `--show-original=true` when it is not.
    #[arg(long, env = "KOTOBA_SHOW_ORIGINAL")]
    pub show_original: Option<bool>,

    /// Start watching the screen immediately (default: true). Pass
    /// `--watch-on-start=false` to begin idle; the toggle hotkey still works.
    #[arg(long, env = "KOTOBA_WATCH_ON_START")]
    pub watch_on_start: Option<bool>,

    /// Watch polling interval in milliseconds (default: 500).
    #[arg(long, env = "KOTOBA_WATCH_INTERVAL_MS")]
    pub watch_interval_ms: Option<u64>,

    /// How long the subtitle stays up after the text leaves the screen, in
    /// milliseconds (default: 2000). Rounded up to whole poll intervals.
    #[arg(long, env = "KOTOBA_HIDE_DELAY_MS")]
    pub hide_delay_ms: Option<u64>,

    /// How long the on-screen text must hold still before it is translated,
    /// in milliseconds (default: 500). Raising it spends fewer API calls on
    /// animated scenes; 0 translates the moment the text changes.
    #[arg(long, env = "KOTOBA_SETTLE_DELAY_MS")]
    pub settle_delay_ms: Option<u64>,

    /// Hide the subtitle automatically when the dialogue leaves the screen
    /// (default: true). Pass `--auto-hide=false` to keep it until the next
    /// line or a manual dismiss.
    #[arg(long, env = "KOTOBA_AUTO_HIDE")]
    pub auto_hide: Option<bool>,

    /// Inject the focused window's title/process into the translation prompt
    /// (default: true). Pass `--game-context=false` to disable.
    #[arg(long, env = "KOTOBA_GAME_CONTEXT")]
    pub game_context: Option<bool>,

    /// Override the translate-now hotkey combo (e.g. "Cmd+Shift+T").
    #[arg(long, env = "KOTOBA_TRANSLATE_HOTKEY")]
    pub translate_hotkey: Option<String>,

    /// Override the watch-toggle hotkey combo (e.g. "Cmd+Shift+W").
    #[arg(long, env = "KOTOBA_TOGGLE_WATCH_HOTKEY")]
    pub toggle_watch_hotkey: Option<String>,

    /// Override the dismiss-subtitle hotkey combo (e.g. "Cmd+Shift+D").
    #[arg(long, env = "KOTOBA_DISMISS_HOTKEY")]
    pub dismiss_hotkey: Option<String>,

    /// Override the reveal-speed-cycle hotkey combo (e.g. "Cmd+Shift+S").
    #[arg(long, env = "KOTOBA_CYCLE_SPEED_HOTKEY")]
    pub cycle_speed_hotkey: Option<String>,

    /// Enable the personal glossary (default: true).
    #[arg(long, env = "KOTOBA_GLOSSARY_ENABLED")]
    pub glossary_enabled: Option<bool>,

    /// Override the glossary file path. Defaults to
    /// `<project config dir>/glossary.json`.
    #[arg(long, env = "KOTOBA_GLOSSARY_PATH")]
    pub glossary_path: Option<PathBuf>,

    /// Choose which monitor to capture/overlay on. Accepts:
    ///   * `primary` — whatever the OS marks as primary (default)
    ///   * an integer like `1` — 0-based index into the monitor list
    ///   * any other string — match by monitor name (e.g. "DELL U2723QE")
    #[arg(long, env = "KOTOBA_MONITOR")]
    pub monitor: Option<String>,

    /// Launch the native settings window instead of the overlay worker.
    /// Requires the `settings-ui` build feature.
    #[arg(long, default_value_t = false)]
    pub settings_ui: bool,

    /// AI-revise the session transcript in place: ask the translation model
    /// which lines are actual dialogue and drop menu text, control hints, and
    /// ability names. Prints what was dropped, then exits. The export UI has
    /// the same revision as a button (which only unticks, never deletes).
    #[arg(long, default_value_t = false)]
    pub revise_transcript: bool,

    /// Review this session's translated lines and export them to Anki as
    /// flashcards (with optional generated audio) instead of running the
    /// overlay. Needs Anki open with the AnkiConnect add-on. Requires the
    /// `settings-ui` build feature.
    #[arg(long, default_value_t = false)]
    pub anki_export: bool,

    /// Read an API key from stdin and store it in the OS keychain for the
    /// selected provider (see --provider), then exit. Headless equivalent of
    /// the settings window's key field.
    #[arg(long, default_value_t = false)]
    pub set_api_key: bool,

    /// Drive the watch cascade (capture → hash → change → OCR) against a
    /// fixture PNG and print one JSON line per tick. Skips overlay/hotkeys —
    /// only the screen-capture port is replaced. Exit 0 if at least one tick
    /// yielded NewText; exit 1 otherwise.
    #[arg(long, value_name = "FIXTURE_PNG")]
    pub self_test_auto_detect: Option<PathBuf>,

    /// Render a canned subtitle to a PNG for visual inspection, then exit.
    /// Combine with --at-reveal to freeze the typewriter mid-line.
    #[arg(long, value_name = "OUT_PNG")]
    pub self_test_render: Option<PathBuf>,

    /// Reveal progress (characters) for --self-test-render. Defaults to the
    /// full line.
    #[arg(long)]
    pub at_reveal: Option<usize>,

    /// Headless text mode: print translations to the terminal instead of
    /// showing the overlay. Press Enter to capture + translate the current
    /// screen; type `q` then Enter to quit.
    #[arg(long, default_value_t = false)]
    pub text_mode: bool,

    /// Capture the screen once, translate it, print the JSON result, exit.
    /// Exit 1 if the capture or translation fails.
    #[arg(long, default_value_t = false)]
    pub translate_once: bool,

    /// Translate a fixture PNG through the full LLM path (no screen capture
    /// or recording permission needed), print the JSON result, exit.
    #[arg(long, value_name = "FIXTURE_PNG")]
    pub translate_fixture: Option<PathBuf>,
}
