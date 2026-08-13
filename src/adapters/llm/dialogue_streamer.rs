use crate::ports::dialogue_translator::PartialDialogue;

/// Incrementally extracts the `speaker`, `original_text`, and primary
/// translation string values from an accumulating (incomplete) JSON response,
/// so the typewriter can start revealing while the model is still writing. Key
/// order in the stream does not matter; escape sequences split across
/// chunks are held back until complete.
///
/// Only the primary language streams: the typewriter reveals one line, and
/// the first `"text"` key inside `translations` is that line. Secondary
/// languages land when the completed response parses. Note `"original_text"`
/// does not collide — the needle includes the opening quote.
#[derive(Debug, Default)]
pub struct DialogueStreamer {
    buffer: String,
    last_emitted: Option<PartialDialogue>,
}

impl DialogueStreamer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a stream delta. Returns a fresh snapshot when the visible
    /// fields changed and there is translation text to show.
    pub fn push(&mut self, delta: &str) -> Option<PartialDialogue> {
        self.buffer.push_str(delta);
        let snapshot = PartialDialogue {
            speaker: extract_string(&self.buffer, "speaker").filter(|s| !s.is_empty()),
            original: extract_string(&self.buffer, "original_text").filter(|s| !s.is_empty()),
            translation_so_far: extract_string(&self.buffer, "text").unwrap_or_default(),
        };
        if snapshot.translation_so_far.is_empty() {
            return None;
        }
        if self.last_emitted.as_ref() == Some(&snapshot) {
            return None;
        }
        self.last_emitted = Some(snapshot.clone());
        Some(snapshot)
    }

    pub fn buffer(&self) -> &str {
        &self.buffer
    }
}

fn extract_string(buf: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut search_from = 0;
    loop {
        let idx = buf[search_from..].find(&needle)? + search_from;
        // A match preceded by a backslash is an escaped quote inside some
        // string value, not a real key.
        if idx > 0 && buf.as_bytes()[idx - 1] == b'\\' {
            search_from = idx + needle.len();
            continue;
        }
        let after = &buf[idx + needle.len()..];
        let trimmed = after.trim_start();
        let Some(rest) = trimmed.strip_prefix(':') else {
            search_from = idx + needle.len();
            continue;
        };
        let rest = rest.trim_start();
        let Some(string_body) = rest.strip_prefix('"') else {
            // Value hasn't started arriving yet (or isn't a string).
            return None;
        };
        return Some(decode_partial_json_string(string_body));
    }
}

/// Decode a JSON string body up to its closing quote, or to the end of the
/// buffer if the string is still streaming. An escape sequence cut off by
/// the chunk boundary is held back until the rest arrives. Surrogate-pair
/// halves are skipped mid-stream; the final full parse renders them.
fn decode_partial_json_string(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    loop {
        let Some(c) = chars.next() else {
            break;
        };
        match c {
            '"' => break,
            '\\' => {
                let Some(esc) = chars.next() else {
                    break;
                };
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{0008}'),
                    'f' => out.push('\u{000C}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let hex: String = chars.by_ref().take(4).collect();
                        if hex.len() < 4 {
                            break;
                        }
                        if let Some(ch) =
                            u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                        {
                            out.push(ch);
                        }
                    }
                    _ => {}
                }
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn push_all(chunks: &[&str]) -> (DialogueStreamer, Vec<PartialDialogue>) {
        let mut streamer = DialogueStreamer::new();
        let mut emitted = Vec::new();
        for chunk in chunks {
            if let Some(p) = streamer.push(chunk) {
                emitted.push(p);
            }
        }
        (streamer, emitted)
    }

    #[test]
    fn translation_grows_across_chunks() {
        let (_, emitted) = push_all(&[
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"","original_text":"","translations":[{"lang":"en","text":"Hel"#,
            "lo, wor",
            r#"ld!"}]}"#,
        ]);
        assert_eq!(emitted.len(), 3);
        assert_eq!(emitted[0].translation_so_far, "Hel");
        assert_eq!(emitted[1].translation_so_far, "Hello, wor");
        assert_eq!(emitted[2].translation_so_far, "Hello, world!");
    }

    #[test]
    fn speaker_and_original_appear_when_streamed() {
        let (_, emitted) = push_all(&[
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"Cla"#,
            r#"ire","original_text":"そのような","translations":[{"lang":"en","text":"You"#,
            r#" should know."}]}"#,
        ]);
        let first = emitted.first().unwrap();
        assert_eq!(first.speaker.as_deref(), Some("Claire"));
        assert_eq!(first.original.as_deref(), Some("そのような"));
        assert_eq!(first.translation_so_far, "You");
        let last = emitted.last().unwrap();
        assert_eq!(last.translation_so_far, "You should know.");
    }

    #[test]
    fn no_emission_before_translation_text() {
        let (_, emitted) = push_all(&[
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"Claire","#,
            r#""original_text":"あ","translations":[{"lang":"en","text":""#,
        ]);
        assert!(emitted.is_empty());
    }

    #[test]
    fn escaped_newline_split_across_chunks() {
        let (_, emitted) = push_all(&[
            r#"{"translations":[{"lang":"en","text":"line one\"#,
            r#"nline two"}]}"#,
        ]);
        assert_eq!(emitted.last().unwrap().translation_so_far, "line one\nline two");
        // The dangling backslash never leaks into an emission.
        assert!(emitted.iter().all(|p| !p.translation_so_far.ends_with('\\')));
    }

    #[test]
    fn escaped_quote_inside_translation() {
        let (_, emitted) = push_all(&[r#"{"translations":[{"lang":"en","text":"He said \"hi\" today."}]}"#]);
        assert_eq!(
            emitted.last().unwrap().translation_so_far,
            r#"He said "hi" today."#
        );
    }

    #[test]
    fn unicode_escape_split_across_chunks() {
        let (_, emitted) = push_all(&[
            r#"{"translations":[{"lang":"en","text":"kana: \u30"#,
            r#"42"}]}"#,
        ]);
        assert_eq!(emitted.last().unwrap().translation_so_far, "kana: あ");
    }

    #[test]
    fn key_order_does_not_matter() {
        let (_, emitted) = push_all(&[
            r#"{"translations":[{"lang":"en","text":"Hi."}],"speaker":"Rean","original_text":"やあ"}"#,
        ]);
        let last = emitted.last().unwrap();
        assert_eq!(last.translation_so_far, "Hi.");
        assert_eq!(last.speaker.as_deref(), Some("Rean"));
        assert_eq!(last.original.as_deref(), Some("やあ"));
    }

    #[test]
    fn key_lookalike_inside_a_value_is_ignored() {
        let (_, emitted) = push_all(&[
            r#"{"original_text":"say \"speaker\": now","translations":[{"lang":"en","text":"ok"}]}"#,
        ]);
        let last = emitted.last().unwrap();
        assert_eq!(last.speaker, None);
        assert_eq!(last.original.as_deref(), Some(r#"say "speaker": now"#));
    }

    #[test]
    fn empty_speaker_is_none() {
        let (_, emitted) = push_all(&[r#"{"speaker":"","translations":[{"lang":"en","text":"Hi."}]}"#]);
        assert_eq!(emitted.last().unwrap().speaker, None);
    }

    #[test]
    fn only_the_primary_language_streams() {
        // The second entry arriving must not retarget the typewriter — the
        // reveal follows the first `text` key and nothing else.
        let (_, emitted) = push_all(&[
            r#"{"translations":[{"lang":"en","text":"You should know."},"#,
            r#"{"lang":"ru","text":"Ты должна знать."}]}"#,
        ]);
        assert_eq!(
            emitted.last().unwrap().translation_so_far,
            "You should know."
        );
    }

    #[test]
    fn no_duplicate_emissions_for_unchanged_content() {
        let mut streamer = DialogueStreamer::new();
        assert!(streamer.push(r#"{"translations":[{"lang":"en","text":"Hi"}]}"#).is_some());
        assert!(streamer.push(",").is_none());
        assert!(streamer.push(r#" "has_dialogue":true}"#).is_none());
    }
}
