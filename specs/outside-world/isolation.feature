@spec:outside-world.isolation
@decision:the-daemon-reaches-outside-through-one-door
Feature: Nothing in a scenario reaches the real Mac, GitHub or the network unseen
  A scenario runs the whole daemon against a Mac, a GitHub and providers that are not real. The
  daemon runs every program ("gh", "git", "claude", the Mac's tools) and reaches every host through
  one door. In production the door lets everything through. In a scenario it refuses whatever the
  scenario's own world does not hold, writes it down, and the scenario fails naming it. The world
  holds the commands the scenario plays itself, "git" on the repositories the scenario made, and the
  loopback. The processes a scenario starts end with it, however it ends.

  @id:production-code-uses-the-door @unit
  Scenario: The daemon's code has no other way out
    Given the production code of the daemon's crates
    When the guard reads it
    Then it names every place that runs a program, builds an HTTP client or opens a socket without the door
    And it names none in this repository

  @id:isolated-until-it-ends @unit
  Scenario: While an isolated world is alive, no thread of the process gets out
    Given a process with no isolated world, where a program runs and a host is reachable
    When an isolated world is alive and the daemon runs "gh pr view 7" and connects to "api.github.com"
    Then both are refused as not permitted and written down as "process gh pr view 7" and "network api.github.com"
    And a program run from a thread that never entered that world is refused and written down too
    And "127.0.0.1", "localhost" and "[::1]" stay reachable
    And once the isolated world is gone, a program runs again

  @id:a-leak-fails-the-scenario @unit
  Scenario Outline: What a scenario lets out makes it fail by name
    Given a scenario whose steps all succeed
    When the daemon <reaches out> during the run
    Then the scenario fails with a leak that says "<leak>"

    Examples:
      | reaches out                     | leak                    |
      | runs the program /usr/bin/true  | process /usr/bin/true   |
      | looks up the host example.invalid | network example.invalid |

  @id:git-only-on-its-own-repositories @unit
  Scenario: Git on a repository the scenario did not make is a leak
    Given a scenario whose steps all succeed and a git repository outside the scenario's temporary folder
    When the daemon runs "git status" in that repository
    Then git does not run and the scenario fails with a leak that says "process git status"
    And "git status" in a folder of no repository answers as git does there, with exit code 128, and is no leak

  @id:an-hour-after-a-merge @unit
  Scenario: An hour passes after a merge without a call to the real GitHub
    Given a scenario whose delivered pull request Alondra merged
    When 70 virtual minutes pass, more than the hour between two sweeps of the open pull requests
    Then the scenario ends well, with no leak written down

  @id:hosts-end-with-the-scenario @unit
  Scenario Outline: The processes of a scenario end with it
    Given a scenario that started a host process
    When the scenario <ends>
    Then no process of that host is alive

    Examples:
      | ends                         |
      | ends well                    |
      | fails a check after a restart |
      | panics with the host running |
