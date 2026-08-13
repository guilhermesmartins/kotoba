Feature: Text must hold still before it costs an API call
  The screenshot is the expensive part of a request, and an animated scene
  makes OCR jitter every poll. Firing a translation per jitter meant paying
  for requests the next tick cancelled. Text now has to agree with itself for
  a moment before it is worth translating, and a line that simply stays on
  screen is translated once, not once per tick.

  Background:
    Given a watch pipeline with edit distance threshold 5

  Scenario: a line is translated once it holds still
    Given the text must hold still for 500 ms, polling every 500 ms
    And the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"

  Scenario: a line that keeps sitting there is translated only once
    Given the text must hold still for 500 ms, polling every 500 ms
    And the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is unchanged text

  Scenario: jitter that never settles never costs a call
    Given the text must hold still for 500 ms, polling every 500 ms
    And the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports a change
    And the on-device OCR reads "まったく違う行がここに"
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports a change
    And the on-device OCR reads "三番目のまったく別の行"
    When the watcher ticks
    Then the watch outcome is unchanged text

  Scenario: a screen that holds still settles the line without a second read
    Given the text must hold still for 500 ms, polling every 500 ms
    And the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"
    And the watch outcome carries the captured screenshot

  Scenario: each still poll counts toward a longer settle
    Given the text must hold still for 1000 ms, polling every 500 ms
    And the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"

  Scenario: a still screen does not resurrect a line that vanished
    Given the text must hold still for 500 ms, polling every 500 ms
    And the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports a change
    And the on-device OCR reads ""
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports a change
    And the on-device OCR reads ""
    When the watcher ticks
    Then the watch outcome is text vanished
    Given the change detector reports no change
    When the watcher ticks
    Then the watch outcome is no change

  Scenario: a zero settle delay translates on first sight
    Given the text must hold still for 0 ms, polling every 500 ms
    And the change detector reports a change
    And the on-device OCR reads "こんにちは、世界"
    When the watcher ticks
    Then the watch outcome is new text "こんにちは、世界"
