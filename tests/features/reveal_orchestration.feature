Feature: Streaming reveal orchestration
  Partial translations streamed from the model feed the typewriter buffer
  while the model is still responding; the reveal never outruns the stream,
  and the speaker name pops in as soon as it is known.

  Background:
    Given a translated dialogue pipeline targeting "en"

  Scenario: streamed partials feed the typewriter before the final arrives
    Given the reveal speed is Fast
    And the translator streams the partials:
      | Hel        |
      | Hello, wor |
    And the final translation is delayed by 80 milliseconds
    And the translator returns dialogue with text "Hello, world!" and no speaker
    When the frame is translated and revealed
    Then the overlay shows a subtitle
    And the renderer reveal sequence never goes backwards
    And the final render reveals the full dialogue
    And some render happened before the final translation arrived

  Scenario: the speaker appears as soon as it streams in
    Given the reveal speed is Fast
    And the translator streams a partial with speaker "Claire" and text "You"
    And the final translation is delayed by 80 milliseconds
    And the translator returns dialogue from "Claire" with text "You should know." and original "知ってるはず"
    When the frame is translated and revealed
    Then the first render used the partial text "You"
    And the first render already showed speaker "Claire"
