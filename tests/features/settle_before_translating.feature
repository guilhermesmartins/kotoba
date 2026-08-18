Feature: Text must hold still before it costs an API call
  An animated scene makes OCR jitter every poll, and firing a translation per
  jitter meant paying for requests the next tick cancelled. When a settle
  delay is configured, text has to agree with itself for a moment before it
  is reported — and once reported, sightings of that same reading stay
  quiet until the reading moves or the text leaves the screen. A line the
  watcher cannot tell apart from the reported one is the reported one.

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

  Scenario: a line that keeps sitting there is reported exactly once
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

  Scenario: a settled genuinely different line is reported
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
    And the on-device OCR reads "全然違う次の台詞がここにある"
    When the watcher ticks
    Then the watch outcome is unchanged text
    Given the change detector reports a change
    And the on-device OCR reads "全然違う次の台詞がここにある"
    When the watcher ticks
    Then the watch outcome is new text "全然違う次の台詞がここにある"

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
