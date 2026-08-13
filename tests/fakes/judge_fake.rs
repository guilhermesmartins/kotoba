use std::collections::HashSet;
use std::sync::Mutex;

use async_trait::async_trait;
use kotoba::domain::transcript::{LineVerdict, TranscriptEntry};
use kotoba::ports::dialogue_judge::{DialogueJudge, JudgeError};

#[derive(Debug, Default)]
pub struct FakeDialogueJudge {
    chrome: Mutex<HashSet<String>>,
    asked: Mutex<Vec<String>>,
}

impl FakeDialogueJudge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn deem_chrome(&self, original: &str) {
        self.chrome
            .lock()
            .expect("fake judge mutex poisoned")
            .insert(original.to_owned());
    }

    pub fn asked_count(&self) -> usize {
        self.asked.lock().expect("fake judge mutex poisoned").len()
    }
}

#[async_trait]
impl DialogueJudge for FakeDialogueJudge {
    async fn judge(&self, entries: &[TranscriptEntry]) -> Result<Vec<LineVerdict>, JudgeError> {
        let chrome = self.chrome.lock().expect("fake judge mutex poisoned");
        let mut asked = self.asked.lock().expect("fake judge mutex poisoned");
        Ok(entries
            .iter()
            .map(|entry| {
                asked.push(entry.identity().to_owned());
                if chrome.contains(entry.identity()) {
                    LineVerdict::Noise
                } else {
                    LineVerdict::Dialogue
                }
            })
            .collect())
    }
}
