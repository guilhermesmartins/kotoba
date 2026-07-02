# CLAUDE.md — `kotoba`

A Rust desktop app that watches the screen, automatically detects when new dialogue/subtitle text appears (games, anime, movies), translates it with an AI vision model, and renders it as a movie-style subtitle at the bottom of the screen — replicating the display UX of hajimari-no-overlay: bottom black gradient band, white outlined text, speaker name above, optional original-language line below, character-by-character **typewriter reveal**. Watching starts ON at launch; everything is runtime-switchable via hotkeys and the settings GUI. Default provider OpenAI (OpenRouter supported), default target language English.

Every file in this repo follows **all five disciplines together**. None is optional; they reinforce each other.

## 1. Business-Driven Development (BDD)

- Every user-facing behavior is specified first as a Gherkin `.feature` file in `tests/features/`.
- Step definitions live in `tests/cucumber.rs` (the cucumber-rs entry point) and run via `cargo test --test cucumber`.
- Behaviors do not exist until there is a passing scenario. PRs land feature-first.
- Step definitions consume the same ports the production code consumes; in-memory fakes live under `tests/fakes/`, never in `src/`.

## 2. Domain-Driven Design (DDD)

- The domain crate owns the ubiquitous language. Modules are named after concepts the user would recognize: `subtitle`, `typewriter`, `dialogue`, `provider`, `game_context`, `language`, `hotkey`, `screenshot`, `settings`.
- Aggregates (`Settings`, `Subtitle`) are opaque + immutable; state transitions return `Result<Aggregate, DomainError>`. `Settings` is constructed via a `bon::Builder` derive (named, type-checked, no positional arg explosion); runtime mutations use chained `with_*` consume-and-return methods.
- Each bounded module exposes its concept and only that concept.

## 3. Negative Space Programming

Make illegal states unrepresentable. The surface area of "things that could go wrong" is shrunk by the type system, not by runtime checks. Concretely:

- Smart constructors gatekeep every value object (private field + `pub fn new() -> Result<Self, DomainError>`).
- Every enum is matched exhaustively. **No `_` wildcards in domain or use-case code.**
- The overlay lifecycle uses the **type-state** pattern (`OverlayHidden` vs `OverlayVisible` traits) — "hide a hidden overlay" is a compile error.
- `NonZeroUsize` / `NonZeroU32` for size fields where zero is invalid.
- `Result<T, E>` everywhere with **per-module sum errors**; `.unwrap()`, `.expect()`, `panic!`, `todo!`, `unimplemented!` are forbidden in `src/` — `[lints.clippy]` in `Cargo.toml` enforces this mechanically. Test code may shadow with `#![allow(...)]`.
- Derived data (perceptual hashes, reveal progress) is computed on demand from the source, never stored alongside and risked going stale.
- No `Option<bool>` tricks for multi-shape values — use discriminated unions.

## 4. Hexagonal Architecture

- Dependency direction: `main.rs → adapters → ports → domain`.
- `src/domain/` imports nothing but stdlib + sibling domain modules. **No `tokio`, no `reqwest`, no `xcap`, no `winit`, no `std::fs` in domain.**
- `src/ports/` defines traits for every external dependency. Traits are sync where possible; `async-trait` only when the implementation must be async.
- `src/adapters/` implement ports and are the only place I/O lives.
- `src/main.rs` is the composition root — the only place adapters are constructed and wired together.

## 5. No Primitive Obsession (Value Objects)

- Every value crossing a domain boundary is an opaque newtype with a **private** field, a `new()` returning `Result<Self, DomainError>`, and read-only accessors.
- **No `String` parameters in domain APIs.** Use `LanguageCode`, `ModelName`, `ApiKey`, etc.
- **No raw tuples** for structured values. Use `Bbox { x, y, w, h }` not `(u32, u32, u32, u32)`.
- Multi-shape values are **discriminated unions**, not `Option<bool>` tricks.

## Test tiers

| Tier | Tool | Purpose |
| ---- | ---- | ------- |
| Acceptance | `cucumber-rs` features under `tests/features/` | The primary correctness gate. Every user-facing behavior. |
| Unit | `#[test]` in domain modules | Value-object constructors, pure transformations. |
| Snapshot | `tests/render_subtitle.rs` + `image-compare` | Visual regression for subtitle renderer output. |
| Adapter integration | `#[test]` next to each adapter | Real I/O: settings file round-trip, xcap capture, keyring round-trip (`#[ignore]`). |

## Settings & secrets

- Settings persisted to disk at `directories::ProjectDirs::from("dev", "user", "kotoba").config_dir()/settings.json`.
- API keys live in the **OS keyring** (`keyring` v3: macOS Keychain / Windows Credential Manager / Linux Secret Service), written by the settings GUI or `kotoba --set-api-key`. Env vars (`OPENAI_API_KEY`, `OPENROUTER_API_KEY`) override the keyring as an escape hatch. Keys are **never** written to settings.json.
- CLI flags override the settings file; the file overrides hardcoded defaults.
- Watching, reveal speed, target language, and provider switch at runtime via hotkey/GUI — never via config edit + restart.

## Cross-platform

- Targets: macOS (primary), Windows, Linux X11. Wayland is best-effort.
- Click-through, transparency, and always-on-top all flow through winit 0.30's portable API (`set_cursor_hittest(false)`, `WindowLevel::AlwaysOnTop`, `with_transparent(true)`).
- True per-pixel alpha needs `wgpu` with `CompositeAlphaMode::PreMultiplied` — `softbuffer` does NOT support alpha.
- macOS-only FFI lives in `adapters/overlay_window/platform_macos.rs` (NSWindowCollectionBehavior for Spaces / fullscreen apps).
- Exclusive-fullscreen games cannot be overlaid on any OS — users run games in borderless-windowed mode (documented in README).

## Reused code

The capture, OCR, change-detection, LLM-client, and overlay-window code was copied from sibling project `haro` (under "copy & drift" — divergence is fine), which itself copied from `retroarch-subtitle-overlay`. See `adapters/capture_*.rs`, `adapters/ocr/`, `adapters/change_detector/`, `adapters/llm/openai_compat.rs`, `adapters/overlay_window/`, `adapters/subtitle/layout.rs`.

## Workflow rules

- Don't write code comments unless WHY is non-obvious.
- Don't add features beyond what the task requires.
- Don't add error handling for impossible scenarios; validate only at system boundaries.
- Don't write planning/decision/analysis documents.
- The dev-server check for UI changes is: run the bundled `.app` on macOS over a Japanese video/game in borderless-windowed mode and confirm the subtitle appears with the typewriter reveal.
