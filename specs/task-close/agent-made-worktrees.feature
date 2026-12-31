@spec:task-close.agent-made-worktrees
@decision:a-worktree-made-during-its-task-is-the-agents @bazel
Feature: A worktree the agent made for its task ends with it, wherever it is
  An agent may work in another repository, in a worktree it makes with git and names to Alondra
  when it registers the pull request. Its folder may be outside the ones where Alondra keeps
  worktrees, or in one that Alondra keeps for another repository. That worktree is the agent's
  when a task recorded it as made by its agent and git made it while that task was open: after
  the task was created and, once it ended, before its end. It is then released like any other
  worktree of the task. Every other worktree outside Alondra's folders is the user's own and
  stays as it is, and so is a main checkout, always.

  Scenario Outline: A clean worktree the agent made goes when its task ends
    Given open task "t-a" whose agent made a worktree of repository "other" on branch "fix/parse-config" in <folder>, and Alondra recorded it
    And it holds no uncommitted file and every commit of it is on a remote
    When "t-a" ends
    Then the folder of that worktree does not exist and its branch still exists
    And the record of that worktree in "t-a" ends as "removed"
    And no card is raised for "t-a"

    Examples:
      | folder                                                                      |
      | a folder of the worktrees volume with no record of a repository             |
      | a folder of the worktrees volume with the record of another repository      |
      | a folder beside the checkout of "other"                                     |

  Scenario Outline: Unsaved work in a worktree the agent made goes to the card
    Given open task "t-a" whose agent made a worktree of repository "other" outside Alondra's folders, and Alondra recorded it
    And it holds <work>
    When "t-a" is cancelled
    Then the folder is still on disk with every file it had
    And the unsaved work card of "t-a" names that worktree with "<said>"
    And answering the card "Discard the work" removes the folder

    Examples:
      | work                          | said                 |
      | the untracked file "notes.md" | 1 uncommitted file   |
      | 1 commit on no remote         | 1 commit not pushed  |

  Scenario Outline: A worktree the agent did not make stays as the user's own
    Given open task "t-a" that recorded <folder>, with nothing unsaved in it
    When "t-a" ends and then the daemon starts
    Then the folder is still on disk with every file it had
    And its record in "t-a" ends as the user's own
    And no card is raised for "t-a"

    Examples:
      | folder                                                                                   |
      | a worktree of "other" outside Alondra's folders that git made before "t-a" was created   |
      | the main checkout of "other"                                                             |

  Scenario: A worktree an earlier task's agent made goes with the task that took it over
    Given task "t-a" whose agent made a worktree of repository "other" outside Alondra's folders, and Alondra recorded it
    And "t-a" ended while open task "t-b" worked in that worktree
    When "t-b" ends with nothing unsaved in it
    Then the folder of that worktree does not exist
    And the record of that worktree in "t-b" ends as "removed"

  Scenario Outline: The start releases what an older version recorded as the user's own
    Given done task "t-a" with the record of a worktree of "other" outside Alondra's folders that an older version ended as the user's own
    And that worktree <state>
    When the daemon starts
    Then <outcome>

    Examples:
      | state                                                                       | outcome                                                                                       |
      | was made by git while "t-a" was open and holds nothing unsaved              | the folder does not exist and its record ends as "removed"                                    |
      | was made by git while "t-a" was open and holds the untracked file "notes.md" | the folder is still on disk and the user gets one card naming it with "1 uncommitted file"    |
      | was made by git while "t-a" was open and another program locked it          | the folder is still on disk, its record ends as "left locked" and no card is raised           |
      | was made by git while "t-a" was open and open task "t-b" works in it        | the folder is still on disk and no card is raised                                             |
      | was made by git before "t-a" was created                                    | the folder is still on disk, its record still ends as the user's own and no card is raised    |
      | was made by git at the same path after "t-a" ended                          | the folder is still on disk, its record still ends as the user's own and no card is raised    |
