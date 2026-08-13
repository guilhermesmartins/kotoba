Feature: AI revision keeps the dialogue, drops the game's chrome
  A session transcript picks up everything the screen showed: menu items,
  button prompts, tutorial popups, attack names. None of those deserve a
  flashcard. The revision asks the model which lines are actually someone
  speaking and drops the rest — and a line that arrived with a speaker name
  is dialogue by definition, no model call needed.

  Background:
    Given a session transcript recorder for source language "ja"
    And a line originally "こんにちは、世界" spoken by "レイ" translated to en "Hello, world" is recorded
    And a line originally "天翔斬" translated to en "Heaven-Soaring Slash" is recorded
    And a line originally "扉は固く閉ざされている" translated to en "The door is firmly shut" is recorded

  Scenario: ability names and menu text are marked as noise
    Given the judge deems "天翔斬" game chrome
    When the transcript is revised
    Then the revision drops "天翔斬"
    And the revision keeps "こんにちは、世界"
    And the revision keeps "扉は固く閉ざされている"

  Scenario: a line with a speaker never costs a judge call
    Given the judge deems "天翔斬" game chrome
    When the transcript is revised
    Then the judge was consulted on 2 lines

  Scenario: an all-dialogue transcript survives revision untouched
    When the transcript is revised
    Then the revision keeps "こんにちは、世界"
    And the revision keeps "天翔斬"
    And the revision keeps "扉は固く閉ざされている"
