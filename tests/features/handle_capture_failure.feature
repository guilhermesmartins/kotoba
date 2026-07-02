Feature: Handle capture failure
  Capture failures (missing screen-recording permission, disconnected
  display) surface as errors and never corrupt the overlay.

  Scenario: capture failure during a watch tick surfaces the error
    Given a watch pipeline with edit distance threshold 5
    And the change detector reports a change
    And the screen capture fails with permission denied
    When the watcher ticks
    Then the watch tick fails with a capture error
    And the overlay was never touched
