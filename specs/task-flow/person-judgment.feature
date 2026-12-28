@spec:validation-verdicts.person-judgment
@decision:alondra-writes-the-users-judgment
Feature: The user judges the rules that ask for a person
  A rule of a Probata project can ask for the judgment of a person, such as how a screen looks. No
  agent can give it. During the validation the agent asks the user with "ask" and names the check in
  "judges"; Alondra shows the rule and its evidence with two options, and the user's answer is the
  record of that validation. Alondra writes it to Probata's ledger itself; the agent does nothing for
  it. When it cannot be written, Alondra tries again the next time the agent asks for validation or
  delivers. The delivery waits for the judgment like for any other check of the round.

  Background:
    Given a Probata project whose method "look" is a capture judged by "person"
    And a round at "c1" that lists "billing/refund-screen [look]", whose evidence is "captures/refund.png"

  @id:an-agent-cannot-judge-it @unit
  Scenario: An agent's verdict is refused
    When the validator records "billing/refund-screen [look]" as "met" with "record_validation"
    Then it is refused with "person_judges" saying to ask the user with "ask" and "judges"
    And the check is still pending

  @id:the-card-holds-the-rule-and-its-evidence @unit
  Scenario: The user's card holds what is judged
    When the validator calls "ask" with "judges" "billing/refund-screen [look]"
    Then the user's card shows the title and steps of the rule, its criteria and the image "captures/refund.png" of "c1"
    And its only options are "It holds" and "It does not hold", and in Spanish "Se cumple" and "No se cumple"

  @id:the-answer-is-the-record @unit
  Scenario Outline: The answer records the validation
    Given the user's card that judges "billing/refund-screen [look]"
    When the user presses "<option>" and writes "The total is cut"
    Then the round holds "billing/refund-screen [look]" as "<verdict>" with the reasoning "The total is cut", judged by the user
    And the agent is told the verdict and that Alondra writes it to the ledger

    Examples:
      | option           | verdict |
      | It holds         | met     |
      | It does not hold | unmet   |

  @unit
  Scenario Outline: Alondra writes the answer to the ledger
    Given the user's card that judges "billing/refund-screen [look]", and the task's worktree at "c1"
    When the user presses "<option>" and writes "The total is cut"
    Then "billing/methods/refund-screen/look.json" in "refs/probata/ledger", here and in "origin", holds "<verdict>" at the fingerprint the card showed
    And ".probata/runs/judgements.jsonl" of that worktree holds the same verdict and fingerprint, judged by "person" with the reasoning "The total is cut"
    And the agent made no call for it

    Examples:
      | option           | verdict |
      | It holds         | met     |
      | It does not hold | unmet   |

  @unit
  Scenario Outline: A judgment that could not be written is written the next time it is needed
    Given the user pressed "It holds" on the card that judges "billing/refund-screen [look]" and <what happened> before it reached "origin"
    And every other check of the round is recorded "met" and shared with "origin"
    When the agent calls "<call>" at "c1" and "origin" can be reached
    Then "refs/probata/ledger" of "origin" holds the user's "met" for "billing/refund-screen [look]" once
    And the user is not asked again

    Examples:
      | what happened                 | call                 |
      | "origin" could not be reached | ready_for_validation |
      | "origin" could not be reached | present_result       |
      | Alondra restarted             | ready_for_validation |
      | Alondra restarted             | present_result       |

  @unit
  Scenario: A judgment is not written over files the user did not see
    Given the card that judges "billing/refund-screen [look]" at "c1" is open
    And the task's worktree holds another "captures/refund.png", not committed
    When the user presses "It holds"
    Then "refs/probata/ledger" holds no entry for "billing/refund-screen [look]" at the fingerprint of the new capture
    And the agent is told that the judgment is kept for "c1" and is not in the ledger yet, and why

  @id:words-alone-record-nothing @unit
  Scenario: An answer with words and no option records nothing
    Given the user's card that judges "billing/refund-screen [look]"
    When the user answers only "Which phone is this?"
    Then the check is still pending
    And the agent gets the user's words

  @id:the-delivery-waits @unit
  Scenario: The delivery waits for the user's judgment
    Given every other check of the round is recorded "met" and shared with "origin"
    When the validator presents its final result
    Then it is refused with "validation_pending" naming "billing/refund-screen [look]"

  @id:a-changed-screen-is-judged-again @unit
  Scenario: A judgment counts only for what the user saw
    Given the user judged "billing/refund-screen [look]" as "met" at "c1"
    And commit "c2" changes "captures/refund.png"
    When the agent calls "ready_for_validation" on "c2"
    Then the new round lists "billing/refund-screen [look]" as pending

  @id:an-answer-about-an-older-commit @unit
  Scenario: An answer to a card about an older capture records nothing in the new round
    Given the card that judges "billing/refund-screen [look]" at "c1" is open and the task has a new round at "c2", where the capture changed
    When the user presses "It holds" on that card
    Then the check of the new round is still pending
    And the agent is told that the answer was about an earlier version

  @id:only-what-a-person-judges @unit
  Scenario Outline: A card judges only a pending check that asks for a person
    When the validator calls "ask" with "judges" "<check>"
    Then it is refused with "not_a_person_judgment" naming "<check>"
    And no card is created

    Examples:
      | check                              |
      | billing/refund-what-is-left [unit] |
      | billing/no-such-rule [look]        |
