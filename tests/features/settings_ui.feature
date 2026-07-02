Feature: Settings window drafts
  The settings window edits a draft; only valid drafts can be saved, and
  every change — including the target language — persists to disk so it
  survives a restart.

  Background:
    Given default settings
    And a settings draft from the persisted settings

  Scenario: editing the target language persists through a draft save
    When the draft target language is changed to "pt-BR"
    And the draft is saved
    Then the persisted target language is "pt-br"

  Scenario: an invalid hotkey blocks the save with a field error
    When the draft translate hotkey is changed to "garbage"
    Then the draft cannot be saved
    And the draft reports an error on the translate hotkey field

  Scenario: an invalid base URL blocks the save
    When the draft base URL is changed to "not-a-url"
    Then the draft cannot be saved

  Scenario: switching the provider resets endpoint defaults
    When the draft provider is switched to OpenRouter
    Then the draft base URL is "https://openrouter.ai/api/v1"
    And the draft model is "openai/gpt-4.1-mini"

  Scenario: the reveal speed choice persists
    When the draft reveal speed is changed to Fast
    And the draft is saved
    Then the persisted reveal speed is Fast
