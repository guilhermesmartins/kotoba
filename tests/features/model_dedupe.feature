Feature: The model decides whether the line is already on screen
  Every frame goes to the model together with the line the band is currently
  showing. When the model answers that the frame still shows that same line,
  the band is left untouched and nothing is recorded — no retype, no
  transcript entry, no Anki card. Sameness is the model's judgement, not a
  local text comparison: OCR misreads must not suppress a genuinely new line.

  Background:
    Given a translated dialogue pipeline targeting "en"
    And the reveal speed is Immediate

  Scenario: the model reports the same line is still on screen
    Given the translator returns dialogue with text "You should know." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    And the overlay has received exactly 1 frame
    Given the translator reports the frame repeats the line on the band
    When the frame is translated and revealed
    Then the overlay has received exactly 1 frame
    And the translator was called exactly 2 time

  Scenario: the line on the band is sent with the frame
    Given the translator returns dialogue with text "You should know." and no speaker
    When the frame is translated and revealed
    Then the translator saw no prior line
    When the frame is translated and revealed
    Then the translator saw prior line "You should know."

  Scenario: a same-line verdict leaves a hidden band hidden
    Given the translator reports the frame repeats the line on the band
    When the frame is translated and revealed
    Then the overlay has received exactly 0 frame
