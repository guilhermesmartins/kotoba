Feature: Game context awareness
  The focused window's title and process name are injected into the
  translation prompt so terminology matches the game being played. On
  platforms that cannot tell what is focused (Wayland), translation
  proceeds without context.

  Background:
    Given a translated dialogue pipeline targeting "en"

  Scenario: the focused game reaches the translator
    Given the focused window is process "ed85.exe" titled "Trails into Reverie"
    And the translator returns dialogue with text "Hello." and no speaker
    When the frame is translated with game context
    Then the translator saw process "ed85.exe"
    And the translator saw title "Trails into Reverie"

  Scenario: an unknown focused window degrades gracefully
    Given the platform cannot identify the focused window
    And the translator returns dialogue with text "Hello." and no speaker
    When the frame is translated with game context
    Then the translator saw no game context
    And the overlay shows a subtitle
