Feature: The overlay survives a cancelled reveal
  A newer line detected mid-reveal drops the in-flight translation job. The
  overlay handle must not be dropped along with it — otherwise every later
  reveal fails with "session in invalid state" for the rest of the process.

  Background:
    Given a translated dialogue pipeline targeting "en"

  Scenario: a reveal cancelled mid-show leaves the overlay usable
    Given showing the overlay takes 50 milliseconds
    And the translator returns dialogue with text "Hello, world!" and no speaker
    When a reveal is cancelled while the overlay is mid-show
    And the frame is translated and revealed
    Then the overlay shows a subtitle
