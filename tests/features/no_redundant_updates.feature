Feature: The band stays put when there is nothing new to say
  Watching re-translates whenever the screen changes, and an animated
  background changes constantly. Re-translating a line that turns out to be
  identical must leave the band exactly as it is — restarting the typewriter
  on a line the reader is already reading is worse than doing nothing.

  Background:
    Given a translated dialogue pipeline targeting "en"
    And the reveal speed is Immediate

  Scenario: an identical re-translation never touches the overlay
    Given the translator returns dialogue with text "You should know." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    And the overlay has received exactly 1 frame
    Given the translator returns dialogue with text "You should know." and no speaker
    When the frame is translated and revealed
    Then the overlay has received exactly 1 frame
    And the revealed subtitle dialogue is "You should know."

  Scenario: a genuinely new line still reveals
    Given the translator returns dialogue with text "You should know." and no speaker
    When the frame is translated and revealed
    Then the overlay has received exactly 1 frame
    Given the translator returns dialogue with text "It cannot be helped." and no speaker
    When the frame is translated and revealed
    Then the overlay has received more than 1 frame
    And the revealed subtitle dialogue is "It cannot be helped."

  Scenario: a shorter line sharing a prefix still reveals
    Given the translator returns dialogue with text "You should know that." and no speaker
    When the frame is translated and revealed
    Then the overlay has received exactly 1 frame
    Given the translator returns dialogue with text "You should" and no speaker
    When the frame is translated and revealed
    Then the overlay has received more than 1 frame
    And the revealed subtitle dialogue is "You should"

  Scenario: the same words from a different speaker still reveals
    Given the translator returns dialogue from "Claire" with text "Understood." and original "了解"
    When the frame is translated and revealed
    Then the overlay has received exactly 1 frame
    Given the translator returns dialogue from "Juna" with text "Understood." and original "了解"
    When the frame is translated and revealed
    Then the overlay has received more than 1 frame
    And the revealed subtitle speaker is "Juna"
