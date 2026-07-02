Feature: Personal glossary
  The user's proper-noun glossary is injected into the translation prompt so
  character and place names stay consistent across lines.

  Scenario: glossary terms are injected into the prompt preamble
    Given a glossary mapping "ナルト" to "Naruto" with note "main character"
    Then the glossary preamble contains "ナルト"
    And the glossary preamble contains "Naruto"
    And the glossary preamble contains "main character"

  Scenario: an empty glossary adds nothing to the prompt
    Given an empty glossary
    Then the glossary preamble is empty
