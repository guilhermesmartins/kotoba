Feature: Watch toggle
  Watching is ON when the app starts (the primary flow needs no hotkey) and
  toggles at runtime via hotkey. Toggling it back on starts from a clean
  slate so the current screen text is treated as new.

  Scenario: watching starts on by default
    Given default settings
    Then watching is active

  Scenario: the hotkey toggles watching off and on
    Given default settings
    When the watch toggle hotkey fires
    Then watching is inactive
    When the watch toggle hotkey fires
    Then watching is active

  Scenario: re-enabling watching treats current text as new
    Given default settings
    And a watch pipeline with edit distance threshold 5
    And the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"
    When the watch toggle hotkey fires
    And the watch toggle hotkey fires
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"
