Feature: Session lines become Anki cards in the directions the user picks
  After a session, the transcript is reviewed and exported as Anki notes. Any
  ordered pair of the session's languages is a direction — ja->en, ru->en,
  en->ru — and several directions can be selected at once, producing one card
  per line per direction. The front of each card is voiced with generated
  speech unless the user opts out.

  Background:
    Given a session transcript recorder for source language "ja"
    And a line originally "こんにちは、世界" translated to en "Hello, world" and ru "Привет, мир" is recorded

  Scenario: one card per selected direction
    When cards are built for directions "ja->en, ru->en"
    Then 2 cards are built
    And a card reads "こんにちは、世界" on the front and "Hello, world" on the back
    And a card reads "Привет, мир" on the front and "Hello, world" on the back

  Scenario: every pairing of the session's languages is available
    When cards are built for directions "en->ru, ru->ja"
    Then 2 cards are built
    And a card reads "Hello, world" on the front and "Привет, мир" on the back
    And a card reads "Привет, мир" on the front and "こんにちは、世界" on the back

  Scenario: a line that never saw a direction's language is skipped
    Given a line originally "さようなら" translated to en "Goodbye" is recorded
    When cards are built for directions "ru->en"
    Then 1 card is built
    And a card reads "Привет, мир" on the front and "Hello, world" on the back

  Scenario: a line repeated across the session makes one card
    Given a line originally "さようなら" translated to en "Goodbye" is recorded
    And a line originally "こんにちは、世界" translated to en "Hello, world" and ru "Привет, мир" is recorded
    When cards are built for directions "ja->en"
    Then 2 cards are built

  Scenario: exporting voices the front of every card
    When cards are built for directions "ja->en, ru->en"
    And the cards are exported to deck "kotoba" with front audio
    Then the exporter received 2 notes in deck "kotoba"
    And every exported note carries audio voicing its front text
    And the export report counts 2 added

  Scenario: audio can be declined
    When cards are built for directions "ja->en"
    And the cards are exported to deck "kotoba" without audio
    Then the exporter received 1 note in deck "kotoba"
    And no exported note carries audio
    And speech was synthesized 0 times

  Scenario: two cards sharing a front share one voice line
    When cards are built for directions "ja->en, ja->ru"
    And the cards are exported to deck "kotoba" with front audio
    Then the exporter received 2 notes in deck "kotoba"
    And speech was synthesized 1 time

  Scenario: the destination hears the batch is complete
    File destinations buffer every note and only write the deck package when
    the batch closes, so a finish that never comes would mean an empty file.
    When cards are built for directions "ja->en"
    And the cards are exported to deck "kotoba" without audio
    Then the exporter was told the batch is complete

  Scenario: a note Anki already holds is reported as a duplicate, not an error
    Given Anki already holds a note fronted "こんにちは、世界"
    When cards are built for directions "ja->en, ru->en"
    And the cards are exported to deck "kotoba" with front audio
    Then the export report counts 1 added and 1 duplicate
