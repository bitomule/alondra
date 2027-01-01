@spec:task-close.orphan-subagent-worktrees
@decision:an-ownerless-subagent-worktree-is-alondras-to-clean @bazel
Feature: Subagent worktrees nobody owns are cleaned
  A subagent with an isolated worktree gets a folder named "agent-" and an identifier under
  ".claude/worktrees" of its repository. One that no task holds is nobody's: Alondra looks for
  them in every project it knows when the daemon starts and each time the orchestrator ends a
  turn. One with nothing unsaved is deleted without asking and written to the log. One with
  unsaved work goes to the card of unsaved work and stays on disk until the user answers.

  @id:clean-orphan-removed
  Scenario: A clean subagent folder nobody owns is deleted
    Given project "repo" with worktree "repo/.claude/worktrees/agent-a1" that no task holds
    And it has nothing uncommitted and every commit of it is on a remote
    When the daemon starts
    Then the folder does not exist
    And its branch is still in "repo"
    And the user gets no card

  Scenario: The log names each clean orphan folder deleted
    Given project "repo" with worktree "repo/.claude/worktrees/agent-a1" that no task holds, with nothing unsaved
    When the daemon starts
    Then the daemon's log has one line with "repo/.claude/worktrees/agent-a1", "which no task held" and the space it freed

  @id:unsaved-orphan-asks-once
  Scenario: Unsaved work in an orphan folder raises one card
    Given project "repo" with worktree "repo/.claude/worktrees/agent-a1" that no task holds and that has 8 uncommitted files
    When the daemon starts, stops and starts again
    Then the folder is still on disk
    And the user has exactly one card, whose need in Spanish is "Sin tarea y con trabajo sin guardar: ¿borro «agent-a1»?"
    And the card names "repo/.claude/worktrees/agent-a1" with "8 ficheros sin guardar en un commit"
    And its options are "Borrar" and "Conservar", with "Conservar" recommended

  @id:several-orphans-one-card
  Scenario: Several orphan folders with unsaved work share one card
    Given orphan folders "agent-a1" with 2 uncommitted files and "agent-a2" with 1 commit on no remote
    When the daemon starts
    Then the user has exactly one card, on whose form each of the two folders can be ticked
    And its need in Spanish is "2 carpetas de subagente sin tarea tienen trabajo sin guardar: ¿las borro?"

  @id:delete-answer-deletes
  Scenario: Answering the card with delete removes the folder
    Given the card of orphan folder "agent-a1" with unsaved work
    When the user answers "Borrar"
    Then the folder does not exist

  @id:keep-answer-stays
  Scenario: A kept orphan folder is never asked about again
    Given the card of orphan folder "agent-a1" answered with "Conservar"
    When the daemon starts again
    Then the folder is still on disk
    And no other card is raised

  @id:owned-folders-untouched
  Scenario Outline: A folder somebody owns, or that is not a subagent's, is left alone
    Given <worktree> with nothing unsaved
    When the daemon starts
    Then that folder is still on disk
    And the user gets no card about it

    Examples:
      | worktree                                                                           |
      | "repo/.claude/worktrees/agent-a1" that Claude Code noted for a session of a live task |
      | "repo/.claude/worktrees/agent-a2" recorded as a worktree of a live task            |
      | "repo/.claude/worktrees/agent-a3" locked with git by a running subagent            |
      | "repo/.claude/worktrees/agent-a4" that a live task was launched in                 |
      | "repo/.claude/worktrees/release-0-3-30" that no task holds                         |
      | "repo/scratch/agent-a5" outside ".claude/worktrees"                                |

  @id:orchestrator-turn-end
  Scenario: An orphan that appears while the daemon runs goes when the orchestrator ends a turn
    Given the daemon has started and "repo/.claude/worktrees/agent-a1" appears afterwards with nothing unsaved
    When the orchestrator ends a turn
    Then the folder does not exist

  @id:one-listing-per-sweep
  Scenario: A sweep lists each repository once
    Given 3 projects Alondra knows and no task
    When the orchestrator ends a turn
    Then git is asked for the worktree list of each of the 3 repositories exactly once

  @id:two-sweeps-one-card
  Scenario: Two sweeps at once ask once
    Given orphan folder "agent-a1" with unsaved work
    When a sweep of the daemon's start and a sweep of a turn end run at the same time
    Then the user has exactly one card about "agent-a1"
