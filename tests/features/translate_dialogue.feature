Feature: Translate dialogue into a subtitle
  A detected frame goes to the AI vision translator, which finds the main
  dialogue line on screen, translates it, and the subtitle is revealed on
  the overlay. Menu screens and HUD-only frames produce no dialogue and
  hide any subtitle still on screen.

  Background:
    Given a translated dialogue pipeline targeting "en"

  Scenario: dialogue with a speaker becomes a subtitle
    Given the translator returns dialogue from "Claire" with text "You should be aware, Juna." and original "そのような甘えが"
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    And the revealed subtitle speaker is "Claire"
    And the revealed subtitle dialogue is "You should be aware, Juna."
    And the revealed subtitle original is "そのような甘えが"

  Scenario: anime subtitle without a speaker
    Given the translator returns dialogue with text "It can't be helped." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    And the revealed subtitle has no speaker

  Scenario: a menu screen with no dialogue hides a visible subtitle
    Given the translator returns dialogue with text "First line." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    Given the translator reports no dialogue
    When the frame is translated and revealed
    Then the overlay is hidden

  Scenario: translator failure keeps the previous subtitle on screen
    Given the translator returns dialogue with text "First line." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    Given the translator fails
    When the frame is translated and revealed
    Then the translation fails
    And the overlay still shows the previous subtitle

  Scenario: the typewriter reveal never goes backwards
    Given the reveal speed is Fast
    And the translator returns dialogue with text "Hello there, world!" and no speaker
    When the frame is translated and revealed
    Then the renderer reveal sequence never goes backwards
    And the final render reveals the full dialogue
