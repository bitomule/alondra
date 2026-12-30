@spec:phone-push.live-activity-sends @bazel
Feature: The Mac's log says what became of each Live Activity send
  The counts of the iPhone's Live Activity travel from the Mac to the relay and from the relay to
  Apple. When the iPhone shows old counts, the log of the Mac says where they stopped. A token is
  never written in the log or sent to the Mac: a short fingerprint tells one from another.

  @id:relay-says-what-became
  Scenario Outline: The relay answers what became of the report
    Given <phone>
    When its Mac reports that it is active
    Then the relay accepts the report and answers the state "<state>"

    Examples:
      | phone                                                            | state           |
      | a pairing no phone has registered for the Live Activity          | held            |
      | a registered phone with no Live Activity, in its quiet hours     | no_activity     |
      | a Live Activity whose update token the phone has not registered  | no_update_token |
      | a Live Activity updated less than a minute ago                   | waiting         |
      | a Live Activity with its update token and no push in the last minute | sent        |

  @id:last-push-answer
  Scenario Outline: The answer carries what Apple said to the last push
    Given a Live Activity with its update token
    When its Mac reports and Apple <apple> the update
    Then the answer says the last push was an "update", how many seconds ago, and "<result>"

    Examples:
      | apple                                 | result     |
      | takes                                 | delivered  |
      | says the token is dead for            | dead_token |
      | fails to take, with a server error,   | failed     |

  @id:token-only-as-fingerprint
  Scenario: The token is told only by its fingerprint
    Given a Live Activity with its update token
    When its Mac reports
    Then the answer carries 8 hexadecimal digits that change when the phone registers another token
    And the answer does not contain the token

  @id:every-send-is-logged
  Scenario: Each send leaves one line in the log of the Mac
    Given a phone with a Live Activity
    When the Mac sends its counts and the relay answers
    Then one line names the phone, the counts, the three flags, the state, the fingerprint and the last push

  @id:older-relay-still-accepted
  Scenario: A relay that does not say what became of the report still counts as accepted
    Given a relay that answers 202 with no body, or with one the Mac cannot read
    When the Mac sends its counts
    Then the send counts as accepted
    And its line says the relay did not tell what became of it
