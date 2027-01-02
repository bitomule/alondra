@spec:direct-connection.restart @bazel
Feature: The Mac can be reached again right after it restarts
  When Alondra restarts on the Mac it takes back the processes of its nodes, which can last many
  seconds. The phones do not wait for that: the Mac connects to the relay at once, while it still
  opens its data, and uses the address of the iroh relay it already knew until the relay names one.

  Scenario: The Mac connects to the relay while it takes its nodes back
    Given a Mac that starts and whose nodes are still being taken back
    When the Mac begins to answer on its own port
    Then the relay gets the Mac's connection before the last node is taken back

  Scenario Outline: The iroh relay of the last run is used until the relay names one
    Given a Mac whose last run used the iroh relay "https://one.example.com"
    And a relay that has not answered yet
    When the Mac starts and then the relay <answer>
    Then the Mac's endpoint uses "https://one.example.com" before that answer
    And it uses <after> after it

    Examples:
      | answer                           | after                       |
      | names "https://one.example.com"  | "https://one.example.com"   |
      | names "https://two.example.com"  | "https://two.example.com"   |
      | names none                       | no iroh relay               |

  Scenario: A saved address that cannot be read is as if there were none
    Given a Mac whose saved iroh relay is not a valid address
    When the Mac starts
    Then it starts without an iroh relay and uses the one the relay names

  Scenario: The Mac connects to the relay while it opens its data
    Given a Mac that starts and whose data is still being opened
    When a paired phone connects to it
    Then the relay gets the Mac's connection before the data is open
    And the phone's first request is answered with status 200 as soon as it is

  Scenario: The log says how long each part of a start took
    Given a Mac that starts
    When it answers the first request of a phone
    Then the log has 1 line with the milliseconds of opening its data, preparing what it serves, connecting to the relay and answering that request
