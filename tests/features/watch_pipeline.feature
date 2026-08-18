Feature: Watch pipeline
  While watching, kotoba polls a change detector; when the screen changes it
  captures the monitor, OCRs the frame on-device, and reports new text only
  when the reading really differs from the one already reported — an animated
  scene re-sighting the same line every poll must not cancel the in-flight
  translation, or the subtitle never appears. The screenshot that passed the
  OCR gate travels with the outcome so the translator sees the exact same
  frame.

  Background:
    Given a watch pipeline with edit distance threshold 5

  Scenario: no screen change produces no work
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is no change
    And the screen was never captured

  Scenario: first text on screen is reported as new
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"

  Scenario: a jittered re-reading of the reported line is not re-reported
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界。"
    When the watcher ticks
    Then the watch outcome is unchanged text

  Scenario: after the text vanishes the same line is a fresh episode
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"
    Given the change detector reports a change
    And the on-device OCR reads ""
    When the watcher ticks
    Given the change detector reports a change
    And the on-device OCR reads ""
    When the watcher ticks
    Then the watch outcome is text vanished
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"

  Scenario: genuinely different text is reported as new
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Given the change detector reports a change
    And the on-device OCR reads "全然違うテキストです"
    When the watcher ticks
    Then the watch outcome is new text "全然違うテキストです"

  Scenario: a blank screen is not reported as new text
    Given the change detector reports a change
    And the on-device OCR reads ""
    When the watcher ticks
    Then the watch outcome is unchanged text

  Scenario: the outcome carries the gated screenshot
    Given the change detector reports a change
    And the on-device OCR reads "新しいテキスト"
    When the watcher ticks
    Then the watch outcome carries the captured screenshot
    And the screen was captured exactly once
