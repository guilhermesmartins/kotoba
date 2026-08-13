Feature: The speaker name is translated too
  A Japanese name tag is exactly as unreadable as the line underneath it, so
  each target language carries its own rendering of the speaker — translated
  or transliterated. The band leads with the primary language's name and
  shows the others beside it in parentheses.

  Background:
    Given a translated dialogue pipeline targeting "en,ru"

  Scenario: each language carries its own speaker name
    Given the translator returns dialogue with speakers and translations:
      | en | Vasily | Phew, good grief... |
      | ru | Василы | Фух, ну и дела...   |
    When the frame is translated and revealed
    Then the revealed subtitle speaker is "Vasily"
    And the revealed speaker for "ru" is "Василы"

  Scenario: an untranslated Japanese name tag never reaches the band
    Given the translator returns dialogue with speakers and translations:
      | en | Boy     | Phew, good grief... |
      | ru | Мальчик | Фух, ну и дела...   |
    When the frame is translated and revealed
    Then the revealed subtitle speaker is "Boy"
    And the revealed speaker for "ru" is "Мальчик"

  Scenario: a line with no attributed speaker still has none
    Given the translator returns dialogue with text "It can't be helped." and no speaker
    When the frame is translated and revealed
    Then the revealed subtitle has no speaker

  Scenario: a speaker on the primary line only is still shown
    Given the translator returns dialogue with speakers and translations:
      | en | Vasily | Phew, good grief... |
      | ru |        | Фух, ну и дела...   |
    When the frame is translated and revealed
    Then the revealed subtitle speaker is "Vasily"
    And the revealed subtitle has no speaker for "ru"
