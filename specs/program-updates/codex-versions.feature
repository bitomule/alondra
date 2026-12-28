@spec:program-updates.codex-versions
@decision:codex-is-accepted-from-a-minimum
Feature: Alondra works with Codex 0.163.0 and every later version
  Until now Alondra ran only one exact version of Codex, so updating Codex stopped it. Now it has a
  minimum, as Claude Code and Antigravity have. Alondra is tried with the newest Codex before each
  release that raises what it was tried with, and a later version that fails is marked in the
  catalog, which reaches every Mac without a release.

  @id:from-the-minimum-on @unit
  Scenario Outline: The minimum decides
    Given the Codex installed answers "codex-cli <version>"
    When a Codex task starts
    Then <result>

    Examples:
      | version          | result                                                     |
      | 0.162.0          | it is refused with a reason that names 0.162.0 and 0.163.0 |
      | 0.163.0-alpha.11 | it is refused with a reason that names 0.163.0             |
      | 0.163.0          | it starts                                                  |
      | 0.180.0          | it starts                                                  |
      | 0.181.0-alpha.18 | it starts                                                  |
      | 1.0.0            | it starts                                                  |

  @id:session-of-the-earlier-alondra @unit
  Scenario: A Codex session of the earlier Alondra goes on
    Given a Codex session under way that was started by an Alondra that only accepted 0.163.0
    When this Alondra takes over
    Then it takes the session back and its turn ends with none interrupted

  @id:goes-on-after-the-update @unit
  Scenario: A conversation begun on the old Codex goes on in the new one
    Given a task whose Codex conversation began on 0.163.0 and is at rest
    When Codex becomes 0.180.0 and the task receives a message
    Then the same conversation is resumed on 0.180.0 and answers

  @id:recorded-with-a-current-codex @unit
  Scenario Outline: What a current Codex says is understood
    Given the recording of a real Codex 0.180.0 or later in which a node <does>
    When it is played through Alondra's reading of Codex
    Then the task shows <shown>
    And no message of the recording is left without a meaning

    Examples:
      | does                               | shown                                        |
      | starts and answers                 | the answer and a turn that ended             |
      | edits a file and runs a command    | the edit, the command and its result         |
      | asks to run a command it may not   | a permission card with that command          |
      | is paused in the middle of a turn  | a paused task                                |
      | is resumed after the pause         | the same conversation, working again         |
