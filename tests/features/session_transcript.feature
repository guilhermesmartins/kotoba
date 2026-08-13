Feature: Every revealed line is kept for later study
  A play session leaves a transcript: each line the player actually saw, with
  its original text and every translation. The transcript is what the Anki
  review works from, so a line missing here can never become a card.

  Background:
    Given a session transcript recorder for source language "ja"

  Scenario: a revealed subtitle lands in the transcript
    When a line originally "こんにちは、世界" translated to en "Hello, world" and ru "Привет, мир" is recorded
    Then the transcript holds 1 entry

  Scenario: the same line revealed twice in a row is recorded once
    When a line originally "こんにちは、世界" translated to en "Hello, world" and ru "Привет, мир" is recorded
    And a line originally "こんにちは、世界" translated to en "Hello, world" and ru "Привет, мир" is recorded
    Then the transcript holds 1 entry

  Scenario: a new line after a repeat is recorded again
    When a line originally "こんにちは、世界" translated to en "Hello, world" and ru "Привет, мир" is recorded
    And a line originally "さようなら" translated to en "Goodbye" is recorded
    Then the transcript holds 2 entries
