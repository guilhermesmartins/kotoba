Feature: Subtitles in more than one language
  A frame can be translated into several target languages in a single model
  call — the image is the expensive part and it is identical for every
  language. The band stacks one line per language in the configured order,
  and the typewriter reveals the first of them.

  Scenario: two target languages produce two subtitle lines
    Given a translated dialogue pipeline targeting "en,ru"
    And the translator returns dialogue from "Claire" with translations:
      | en | You should know. |
      | ru | Ты должна знать. |
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    And the revealed subtitle has 2 translation lines
    And the revealed translation for "en" is "You should know."
    And the revealed translation for "ru" is "Ты должна знать."

  # Which language *leads* is decided when the model's reply is mapped into the
  # domain — the model is not trusted to honour the requested order. That lives
  # in the wire adapter and is covered by its unit tests
  # (the_configured_order_wins_over_the_models_order).
  Scenario: the band leads with the primary translation
    Given a translated dialogue pipeline targeting "ru,en"
    And the translator returns dialogue from "Claire" with translations:
      | ru | Ты должна знать. |
      | en | You should know. |
    When the frame is translated and revealed
    Then the primary revealed translation is in "ru"

  Scenario: a single target language still produces one line
    Given a translated dialogue pipeline targeting "en"
    And the translator returns dialogue with text "It can't be helped." and no speaker
    When the frame is translated and revealed
    Then the revealed subtitle has 1 translation lines
    And the revealed subtitle dialogue is "It can't be helped."

  Scenario: the typewriter reveals the primary language
    Given a translated dialogue pipeline targeting "en,ru"
    And the reveal speed is Fast
    And the translator returns dialogue from "Claire" with translations:
      | en | Hello there, world! |
      | ru | Привет, мир!        |
    When the frame is translated and revealed
    Then the renderer reveal sequence never goes backwards
    And the final render reveals the full dialogue

  Scenario: a language the model omits is simply absent
    Given a translated dialogue pipeline targeting "en,ru"
    And the translator returns dialogue from "Claire" with translations:
      | en | You should know. |
    When the frame is translated and revealed
    Then the revealed subtitle has 1 translation lines
    And the revealed translation for "en" is "You should know."
