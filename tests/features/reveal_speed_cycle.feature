Feature: Reveal speed cycling
  The user cycles the typewriter speed at runtime with a hotkey; it wraps
  around after the last speed.

  Scenario: the speed cycles through Slow, Normal, Fast, Immediate and wraps
    Given the reveal speed is Slow
    When the reveal speed is cycled
    Then the reveal speed is Normal
    When the reveal speed is cycled
    Then the reveal speed is Fast
    When the reveal speed is cycled
    Then the reveal speed is Immediate
    When the reveal speed is cycled
    Then the reveal speed is Slow

  Scenario: cycling the speed persists to settings
    Given default settings
    When the cycle speed use case runs
    Then the persisted reveal speed is Fast

  Scenario Outline: each speed maps to its per-character delay
    Given the reveal speed is <speed>
    Then the per-character delay is <ms> milliseconds

    Examples:
      | speed     | ms |
      | Slow      | 30 |
      | Normal    | 20 |
      | Fast      | 10 |
      | Immediate | 0  |
