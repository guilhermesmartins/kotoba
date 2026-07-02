Feature: Dismiss overlay
  The dismiss hotkey blanks the subtitle band until the next detection.

  Background:
    Given a translated dialogue pipeline targeting "en"

  Scenario: dismissing hides a visible subtitle
    Given the translator returns dialogue with text "Hello." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    When the overlay is dismissed
    Then the overlay is hidden

  Scenario: dismissing an already-hidden overlay is a no-op
    When the overlay is dismissed
    Then the overlay is hidden
