@spec:pinned-tools.agent-sdk
Feature: One command raises the Agent SDK
  The Agent SDK is the library Alondra uses to talk to Claude Code. It is fixed in each release of
  Alondra, because a new one can change how they talk. For a maintainer, "make agent-sdk" raises it
  everywhere at once: the package, its lock file, the licenses Alondra ships and the versions
  written in the tests. It only changes files of the checkout: the tests decide whether it is good.

  @id:raises-everything @unit
  Scenario: Everything that names the version moves together
    Given a checkout that fixes the Agent SDK at 0.3.322, and 0.3.358 as the newest published
    When "make agent-sdk" runs
    Then "agent-host/package.json" and "agent-host/pnpm-lock.yaml" fix 0.3.358, and "THIRD_PARTY_NOTICES.md" passes its own check
    And no file git follows names the Agent SDK 0.3.322
    And it prints "Agent SDK 0.3.322 → 0.3.358" and the files it changed

  @id:a-given-version @unit
  Scenario: A version can be chosen
    Given a checkout that fixes the Agent SDK at 0.3.322
    When "make agent-sdk VERSION=0.3.350" runs
    Then every place fixes 0.3.350

  @id:nothing-by-halves @unit
  Scenario Outline: When it cannot finish it leaves the checkout as it was
    Given a checkout that fixes the Agent SDK at 0.3.322
    When "make agent-sdk" runs and <failure>
    Then it ends with 1 and says what failed
    And every file of the checkout has the bytes it had

    Examples:
      | failure                                     |
      | the npm registry does not answer            |
      | the version asked for does not exist        |
      | the licenses cannot be generated            |

  @id:already-there @unit
  Scenario: Raising it to the version it has changes nothing
    Given a checkout that fixes the Agent SDK at the newest published
    When "make agent-sdk" runs
    Then it ends with 0, says that it is already the newest and changes no file
