Feature: A line already translated costs nothing to show again
  The screenshot is the expensive half of a request, and a playthrough
  re-reads the same lines constantly — revisited scenes, re-read dialogue,
  menu descriptions. A line the OCR gate has seen before is served from
  memory instead of the model.

  Background:
    Given a translated dialogue pipeline targeting "en"
    And the reveal speed is Immediate

  Scenario: the same line the second time costs no API call
    Given the OCR gate read "ふう、やれやれ……" from the frame
    And the translator returns dialogue with text "Phew, good grief..." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    And the translator was called exactly 1 time
    When the frame is translated and revealed
    Then the translator was called exactly 1 time
    And the revealed subtitle dialogue is "Phew, good grief..."

  Scenario: a different line is still translated
    Given the OCR gate read "ふう、やれやれ……" from the frame
    And the translator returns dialogue with text "Phew, good grief..." and no speaker
    When the frame is translated and revealed
    Then the translator was called exactly 1 time
    Given the OCR gate read "まったく別の台詞" from the frame
    And the translator returns dialogue with text "A different line." and no speaker
    When the frame is translated and revealed
    Then the translator was called exactly 2 time
    And the revealed subtitle dialogue is "A different line."

  Scenario: without an OCR reading there is nothing to key on
    Given the translator returns dialogue with text "Phew, good grief..." and no speaker
    When the frame is translated and revealed
    Then the translator was called exactly 1 time
    When the frame is translated and revealed
    Then the translator was called exactly 2 time
