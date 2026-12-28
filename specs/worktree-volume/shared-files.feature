@spec:worktree-volume.shared-files
Feature: A new worktree shares on disk the files it has in common with another open one
  When Alondra makes a worktree it looks, among the open checkouts of the same repository on the
  same volume, for the one closest to the commit asked for, and clones the files both have equal
  instead of writing them again: both folders use the same space until one of them changes the file.
  Git then checks the content of every cloned file against the commit and writes what does not
  match or is missing. Sharing only saves space. When it is not possible the worktree is made as
  without it.

  @unit
  Scenario Outline: A new worktree shares the files it has in common with the closest open one
    Given a repository with a file of 4 MB, open worktree "near" that has it as the commit asked for does, and open worktree "far" that has another version of it
    When Alondra makes <worktree>
    Then its file of 4 MB takes no space of its own on the disk
    And a file that no open worktree has as the commit does takes its own space

    Examples:
      | worktree                                                |
      | the worktree of a new task                              |
      | the worktree of a subagent of a task                    |
      | again a worktree it released while its task waited      |

  @unit
  Scenario: A worktree that shares files is exactly the commit asked for
    Given an open worktree with a changed file of the same length, a staged change, a deleted file, a file with other permissions, an untracked file and an ignored file
    When Alondra makes another worktree that shares its files
    Then each file of the new worktree has the content and the permissions the commit gives it
    And the new worktree holds only the files of the commit and "git status" in it lists nothing
    And the "post-checkout" hook of the repository ran once in it

  @unit
  Scenario: Worktrees that share files stay independent
    Given two worktrees that share a file
    When the file changes in one of them and then the worktree the other was cloned from is deleted
    Then the file of the other keeps the content of its commit

  @unit
  Scenario Outline: Without anything to share the worktree is made in full
    Given a repository where <obstacle>
    When Alondra makes a worktree
    Then the worktree holds every file of its commit and "git status" in it lists nothing
    And the launch goes on with no error

    Examples:
      | obstacle                                                             |
      | no open checkout is on the volume of the new worktree                |
      | the disk refuses to clone a file                                     |
      | the closest worktree is deleted while its files are cloned           |
      | git converts the files when it writes them, as with CRLF line ends   |

  @unit
  Scenario: The space a deletion frees counts only what comes back to the disk
    Given two worktrees that share a file of 4 MB, each with 1 MB of its own
    When Alondra deletes one and then the other
    Then the space it says the first freed is under 2 MB
    And the space it says the second freed is at least 5 MB
