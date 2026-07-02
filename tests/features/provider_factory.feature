Feature: Provider factory
  OpenAI and OpenRouter both speak the OpenAI chat-completions dialect; the
  factory picks the endpoint and default model per provider, and the base
  URL is always user-overridable — never hard-coded only.

  Scenario: OpenAI is the default provider with its default endpoint and model
    Given a provider config for OpenAI
    When the translator is built
    Then the translator endpoint is "https://api.openai.com/v1/chat/completions"
    And the translator model is "gpt-4.1-mini"

  Scenario: OpenRouter routes through openrouter.ai
    Given a provider config for OpenRouter
    When the translator is built
    Then the translator endpoint is "https://openrouter.ai/api/v1/chat/completions"
    And the translator model is "openai/gpt-4.1-mini"

  Scenario: a custom base URL is respected
    Given a provider config for OpenAI with base URL "http://localhost:8080/v1"
    When the translator is built
    Then the translator endpoint is "http://localhost:8080/v1/chat/completions"

  Scenario: a custom model is respected
    Given a provider config for OpenRouter with model "anthropic/claude-sonnet-4-6"
    When the translator is built
    Then the translator model is "anthropic/claude-sonnet-4-6"
