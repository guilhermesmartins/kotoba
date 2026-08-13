Feature: Auto-hide when the dialogue leaves the screen
  The subtitle should only be visible while its dialogue is on screen. When
  the dialogue box closes — end of a conversation, combat, racing — the
  overlay hides itself; when dialogue comes back, watching detects it and
  the subtitle returns. Two hide paths: the OCR gate seeing the text vanish
  locally (free, debounced), and the translator confirming a frame has no
  dialogue (covers screens where HUD text keeps the OCR busy).

  Background:
    Given a translated dialogue pipeline targeting "en"
    And a watch pipeline with edit distance threshold 5

  Scenario: the watch reports vanished text after the blank screen persists
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"
    Given the change detector reports a change
    And the on-device OCR reads ""
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is text vanished

  Scenario: the band survives a blank second but goes after two
    Given the overlay hides 2000 ms after the text goes, polling every 500 ms
    And the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"
    Given the change detector reports a change
    And the on-device OCR reads ""
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is text vanished

  Scenario: a single blank flash between lines does not report vanished
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"
    Given the change detector reports a change
    And the on-device OCR reads ""
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports a change
    And the on-device OCR reads "次のセリフはこちらです"
    When the watcher ticks
    Then the watch outcome is new text "次のセリフはこちらです"

  Scenario: vanished is reported once per dialogue episode
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Given the change detector reports a change
    And the on-device OCR reads ""
    When the watcher ticks
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is text vanished
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is no change

  Scenario: a blank screen with no prior dialogue never reports vanished
    Given the change detector reports a change
    And the on-device OCR reads ""
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is no change

  Scenario: a no-dialogue frame hides a visible subtitle
    Given the translator returns dialogue with text "First line." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    Given the translator reports no dialogue
    When the frame is translated and revealed
    Then the overlay is hidden

  Scenario: a no-dialogue frame while hidden leaves the overlay alone
    Given the translator reports no dialogue
    When the frame is translated and revealed
    Then the overlay is hidden
    And the overlay was never shown

  Scenario: dialogue returning after a hide shows the subtitle again
    Given the translator returns dialogue with text "First line." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    When the vanished signal is handled
    Then the overlay is hidden
    Given the translator returns dialogue with text "Second line." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    And the revealed subtitle dialogue is "Second line."

  Scenario: disabling auto-hide keeps the subtitle up
    Given auto-hide is disabled
    And the translator returns dialogue with text "First line." and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    Given the translator reports no dialogue
    When the frame is translated and revealed
    Then the overlay still shows the previous subtitle
    When the vanished signal is handled
    Then the overlay still shows the previous subtitle
