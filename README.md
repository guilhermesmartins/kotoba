# kotoba — 言葉

An always-on AI screen-translation subtitle overlay for games, anime, and
movies. kotoba watches your screen, automatically detects when new dialogue
appears, translates it with an AI vision model, and shows it as a movie-style
subtitle at the bottom of the screen — white outlined text over a black
gradient band, speaker name above, revealed character-by-character like the
game's own text crawl. The display replicates
the UX of the [hajimari-no-overlay](https://github.com/aymeric-giraudet/hajimari-no-overlay)
/ kuro-no-overlay fan-translation teleprompters, with the manual advancing
replaced by automatic on-device text detection.

## How it works

```
watch (every 500 ms, ON at launch)
  └─ perceptual-hash change detection        cheap, local
       └─ on-device OCR gate                 Apple Vision / Windows OCR / PaddleOCR
            └─ text really changed?          edit-distance dedup
                 └─ AI vision translation    OpenAI / OpenRouter, streaming
                      └─ subtitle band       typewriter reveal, click-through overlay
```

The expensive AI call only happens when new text genuinely appeared, has
**held still for `--settle-delay-ms`** (500ms by default, so the OCR jitter of
an animated scene doesn't fire a request per frame), and has **not been
translated before** — recent lines are served from an in-memory cache keyed on
what the OCR gate read, so a revisited scene costs nothing. The
streaming response feeds the typewriter, so the line starts revealing while
the model is still writing.

The subtitle also **hides itself when the dialogue leaves the screen** — end
of a conversation, combat, racing. Two paths: the OCR gate noticing the text
vanished (free, debounced over `--hide-delay-ms`, 2s by default, so a pause
between lines doesn't flicker),
and the model confirming a frame has no dialogue when HUD text keeps the OCR
busy. When dialogue comes back, watching detects it and the subtitle returns.
`--auto-hide=false` (or the settings checkbox) keeps subtitles up until the
next line instead.

The **original line is not repeated on the band**. kotoba reads it off the
screen, so it is already sitting there behind the subtitle — printing the
Japanese again is duplication, not context. `--show-original` brings it back
for the cases where it earns its space: hard subs that cut away, or checking
what the model actually read.

## Requirements

- **Games must run in borderless-windowed mode** (a.k.a. windowed fullscreen).
  Exclusive fullscreen bypasses the OS compositor on every platform — no
  overlay of any kind can draw over it, and capture misbehaves too. Borderless
  looks identical and costs nearly nothing on modern systems.
- **macOS**: grant Screen Recording permission (System Settings → Privacy &
  Security). The same permission also lets kotoba read the focused window's
  title for game-context-aware translation.
- **Windows**: nothing special; the Japanese language pack improves the
  Windows-OCR detection gate.
- **Linux**: X11 works fully. Wayland is best-effort: capture goes through the
  xdg-desktop-portal (one consent dialog), hotkeys need a GlobalShortcuts
  portal (GNOME 45+/KDE 6), game-context detection is unavailable, and band
  positioning depends on the compositor.
- A **TTF font** with target+source language coverage. On macOS the bundled
  default is Arial Unicode; elsewhere pass `--font /path/to/font.ttf`.

## Setup

1. Store your API key in the OS keychain (macOS Keychain / Windows Credential
   Manager / Linux Secret Service):

   ```sh
   kotoba --set-api-key            # paste the key when prompted
   # or open the GUI:
   kotoba --settings-ui            # needs a build with --features settings-ui
   ```

   The `OPENAI_API_KEY` / `OPENROUTER_API_KEY` environment variables work as
   an escape hatch and always win over the keychain. Keys are never written
   to the settings file.

2. Run `kotoba`. Watching starts immediately; play something with Japanese
   text and subtitles appear as dialogue shows up.

### Providers

OpenAI is the default (`gpt-4.1-mini` — fast enough for near-real-time subtitles; streaming hides the rest). OpenRouter is built in:

```sh
kotoba --provider openrouter --model anthropic/claude-sonnet-4-6
```

Base URLs are configurable (`--base-url`, settings file, or GUI) so local
proxies and compatible gateways work too. OpenRouter models must support
image input and strict JSON-schema output.

### Several languages at once

`--language` takes a comma-separated list. The band stacks one line per
language, in the order given; the first one leads and is what the typewriter
reveals.

```sh
kotoba --language en,ru
```

The **speaker's name is translated too**, once per language: the band leads
with the primary language's rendering and shows the others beside it in a
smaller font — `Claire (Клэр)`, `Boy (Мальчик)`. A Japanese name tag is as
unreadable as the line under it, so it never reaches the band untranslated.

This costs one API call, not one per language — the screenshot is the
expensive part of the request and it is identical for every language, so all
translations come back in a single structured response. The order you
configure wins even if the model answers out of order, and a language the
model skips is simply absent rather than blank.

### Hotkeys (defaults; Cmd on macOS, Ctrl elsewhere)

| Combo | Action |
| ----- | ------ |
| Cmd/Ctrl+Shift+T | Translate the screen right now |
| Cmd/Ctrl+Shift+W | Toggle watching on/off |
| Cmd/Ctrl+Shift+D | Dismiss the subtitle |
| Cmd/Ctrl+Shift+S | Cycle reveal speed (Slow → Normal → Fast → Immediate) |

Everything — target language, provider, speed, hotkeys, monitor — is also
editable in the settings GUI and persists to
`~/Library/Application Support/dev.user.kotoba/settings.json` (per-OS config
dir).

## Anki export

Every line kotoba reveals is appended to a session transcript (original +
all translations). When you're done playing, review it and turn it into
flashcards:

```sh
kotoba --anki-export
```

Pick the lines and the card directions — any ordered pair of the session's
languages (`ja → en`, `ru → en`, `en → ru`, …), several at once — then choose
a destination:

* **Add to Anki** — cards land directly in a running Anki via the
  [AnkiConnect](https://ankiweb.net/shared/info/2055492159) add-on; the deck
  picker lists your existing decks (or type a new name). Re-exports are safe:
  notes Anki already holds are counted as duplicates, not added twice.
* **Save .apkg file** — a standalone deck package (audio included) you can
  import into any Anki — desktop, AnkiDroid, AnkiMobile — no add-on needed.
  Stable note ids make re-importing an update, not a duplicate.

Each card's front is voiced with OpenAI text-to-speech (uses your OpenAI
key; untick the audio box to export silent). "Clear transcript" starts the
next session fresh.

The transcript inevitably picks up game chrome — menu items, "Press E to
guard", attack names. **AI revision** asks the translation model which lines
are actual dialogue: in the review window it's a button that unticks the
noise (nothing is deleted — re-tick anything it gets wrong); on the CLI,

```sh
kotoba --revise-transcript
```

rewrites the transcript in place keeping only dialogue, printing every line
it dropped. Lines that arrived with a speaker name are kept without asking.

## Headless / CI modes

kotoba is fully testable without a display:

```sh
kotoba --self-test-render /tmp/band.png --at-reveal 12   # render the subtitle band to a PNG
kotoba --self-test-render /tmp/band.png --language en,ru # ...one canned line per target language
kotoba --self-test-auto-detect fixture.png                # drive the watch cascade, JSON per tick
kotoba --translate-fixture fixture.png                    # full LLM path from a PNG, JSON out
kotoba --translate-once                                   # capture once, translate, JSON out
kotoba --text-mode                                        # interactive: Enter = translate now
```

## Building

```sh
cargo build --release                         # overlay + CLI
cargo build --release --features settings-ui  # + the settings window
cargo test                                     # unit + snapshot + acceptance (cucumber)
```

Feature flags: `settings-ui` (egui window), `wayland` (portal capture +
hotkeys on Linux), `paddle-fallback` (PaddleOCR ONNX for the detection gate
where no native OCR exists).

Packaging (macOS `.app`/`.dmg`, Windows NSIS installer, Linux AppImage) via
[cargo-packager](https://github.com/crabnebula-dev/cargo-packager). It
builds with `--features settings-ui` (see `before-packaging-command` in
`Cargo.toml`) so the packaged app has the settings and Anki-export windows.
On macOS, scope `-f` to the formats your toolchain can actually build —
`nsis`/`appimage` need Windows/Linux-only tools that a Mac doesn't have:

```sh
cargo packager --release -f app -f dmg   # dist/kotoba.app + dist/kotoba_<version>_<arch>.dmg
```

The result is unsigned — Gatekeeper will flag it on another Mac
(right-click → Open bypasses that for local testing). Distributing it
further needs an Apple Developer ID: `codesign` the `.app`, then
`xcrun notarytool submit` the `.dmg`.

## Architecture

Hexagonal, BDD-first — see `CLAUDE.md` for the five disciplines. The short
version: `src/domain/` is pure (value objects, typewriter, use cases),
`src/ports/` defines traits for every effect, `src/adapters/` implements them
(xcap/portal capture, Apple Vision/WinRT/Paddle OCR, DXGI/perceptual-hash
change detection, OpenAI-compatible LLM client, winit+wgpu band overlay,
keyring secrets), and `src/main.rs` wires it all. Acceptance specs live in
`tests/features/*.feature` and run with `cargo test --test cucumber`.

Capture, OCR, change-detection, LLM-client, and overlay-window code was
copied from the sibling project `haro` under copy-&-drift.
