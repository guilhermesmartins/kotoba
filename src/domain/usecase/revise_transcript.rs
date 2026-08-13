use std::sync::Arc;

use crate::domain::transcript::{LineVerdict, TranscriptEntry};
use crate::ports::dialogue_judge::{DialogueJudge, JudgeError};

pub struct ReviseTranscript {
    judge: Arc<dyn DialogueJudge>,
}

impl ReviseTranscript {
    pub fn new(judge: Arc<dyn DialogueJudge>) -> Self {
        Self { judge }
    }

    /// One verdict per entry, in order. A line that arrived with a speaker
    /// name is dialogue by definition — someone said it — so only the
    /// speakerless lines are put to the judge. A verdict the judge failed to
    /// return keeps its line: revision must never silently eat dialogue.
    pub async fn run(
        &self,
        entries: &[TranscriptEntry],
    ) -> Result<Vec<LineVerdict>, JudgeError> {
        let mut verdicts = vec![LineVerdict::Dialogue; entries.len()];
        let unsure: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.subtitle().speaker().is_none())
            .map(|(index, _)| index)
            .collect();
        if unsure.is_empty() {
            return Ok(verdicts);
        }

        let asked: Vec<TranscriptEntry> = unsure
            .iter()
            .filter_map(|&index| entries.get(index).cloned())
            .collect();
        let judged = self.judge.judge(&asked).await?;
        for (position, &entry_index) in unsure.iter().enumerate() {
            if let (Some(slot), Some(verdict)) =
                (verdicts.get_mut(entry_index), judged.get(position))
            {
                *slot = *verdict;
            }
        }
        Ok(verdicts)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::domain::language::LanguageCode;
    use crate::domain::subtitle::{
        DialogueText, OriginalText, Subtitle, TranslatedLine, Translations,
    };
    use async_trait::async_trait;

    struct ForgetfulJudge;

    #[async_trait]
    impl DialogueJudge for ForgetfulJudge {
        /// Answers for nothing — every verdict is missing.
        async fn judge(
            &self,
            _entries: &[TranscriptEntry],
        ) -> Result<Vec<LineVerdict>, JudgeError> {
            Ok(Vec::new())
        }
    }

    fn entry(original: &str) -> TranscriptEntry {
        let subtitle = Subtitle::builder()
            .translations(Translations::single(TranslatedLine::new(
                LanguageCode::english(),
                DialogueText::new("text").unwrap(),
            )))
            .original(OriginalText::new(original).unwrap())
            .build();
        TranscriptEntry::new(LanguageCode::japanese(), subtitle)
    }

    #[tokio::test]
    async fn a_missing_verdict_keeps_its_line() {
        let revise = ReviseTranscript::new(Arc::new(ForgetfulJudge));
        let verdicts = revise.run(&[entry("こんにちは")]).await.unwrap();
        assert_eq!(verdicts, vec![LineVerdict::Dialogue]);
    }
}
