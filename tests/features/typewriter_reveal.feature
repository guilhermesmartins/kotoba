Feature: Typewriter reveal
  The dialogue line reveals character by character, imitating the game's own
  text crawl, at a user-selectable speed. Streaming translations feed the
  typewriter as they arrive; the reveal never outruns the received text.

  Scenario Outline: characters reveal at the configured speed
    Given a typewriter at <speed> speed
    And the full translation "Hello, world!" has arrived
    When 60 milliseconds elapse
    Then exactly <revealed> characters are revealed

    Examples:
      | speed  | revealed |
      | Slow   | 2        |
      | Normal | 3        |
      | Fast   | 6        |

  Scenario: immediate speed reveals the whole line at once
    Given a typewriter at Immediate speed
    And the full translation "Hello, world!" has arrived
    When 0 milliseconds elapse
    Then exactly 13 characters are revealed
    And the reveal is complete

  Scenario: sub-character elapsed time accumulates across ticks
    Given a typewriter at Slow speed
    And the full translation "Hello" has arrived
    When 10 milliseconds elapse
    And 10 milliseconds elapse
    Then exactly 0 characters are revealed
    When 10 milliseconds elapse
    Then exactly 1 characters are revealed

  Scenario: reveal is clamped to the streamed characters received so far
    Given a typewriter at Fast speed
    And the partial translation "Hel" has streamed in
    When 500 milliseconds elapse
    Then exactly 3 characters are revealed
    And the reveal is not complete
    When the partial translation "Hello" has streamed in
    And 500 milliseconds elapse
    Then exactly 5 characters are revealed

  Scenario: completion requires the stream to be finalized
    Given a typewriter at Fast speed
    And the partial translation "Hi" has streamed in
    When 500 milliseconds elapse
    Then the reveal is not complete
    When the stream is finalized
    Then the reveal is complete

  Scenario: replacement mid-reveal restarts from zero
    Given a typewriter at Fast speed
    And the full translation "Hello, world!" has arrived
    When 60 milliseconds elapse
    Then exactly 6 characters are revealed
    When the dialogue is replaced with "Bye"
    Then exactly 0 characters are revealed
    When the stream is finalized
    And 30 milliseconds elapse
    Then exactly 3 characters are revealed
    And the reveal is complete
