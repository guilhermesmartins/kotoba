Feature: Watch pipeline
  While watching, kotoba polls a change detector; when the screen changes it
  captures the monitor, OCRs the frame on-device, and reports new text only
  when the text really differs from the previous detection. The screenshot
  that passed the OCR gate travels with the outcome so the translator sees
  the exact same frame.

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

  Scenario: near-identical OCR noise is not reported again
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界。"
    When the watcher ticks
    Then the watch outcome is unchanged text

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
