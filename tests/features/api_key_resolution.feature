Feature: API key resolution
  The API key comes from the OS keychain (set via the settings GUI or
  `kotoba --set-api-key`), with the environment variable as an escape hatch
  that always wins. Keys are never written to the settings file.

  Scenario: the environment variable beats the keyring
    Given the keyring holds an OpenAI API key "sk-from-keyring"
    And the environment provides an OpenAI API key "sk-from-env"
    When the API key is resolved for OpenAI
    Then the resolved key is "sk-from-env" from the environment

  Scenario: the keyring is the fallback
    Given the keyring holds an OpenAI API key "sk-from-keyring"
    When the API key is resolved for OpenAI
    Then the resolved key is "sk-from-keyring" from the keychain

  Scenario: a missing key produces an actionable error
    When the API key is resolved for OpenAI
    Then key resolution fails mentioning "OPENAI_API_KEY"
    And key resolution fails mentioning "--set-api-key"

  Scenario: each provider has its own keyring slot
    Given the keyring holds an OpenAI API key "sk-openai"
    When the API key is resolved for OpenRouter
    Then key resolution fails mentioning "OPENROUTER_API_KEY"

  Scenario: storing and deleting a key round-trips
    When an OpenAI API key "sk-new" is stored
    Then the keyring holds an OpenAI key
    When the OpenAI API key is deleted
    Then the keyring holds no OpenAI key
