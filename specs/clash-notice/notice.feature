@spec:clash-notice.notice
@decision:an-agent-reads-of-a-clash-with-its-own-change @bazel
Feature: What the notice says and how it arrives
  The notice informs and asks for nothing: which task, which files, where to read its changes, and
  that the agent decides. It travels as the notice of the rules of a part does, with the outcome of
  the change on Claude and Codex and before the next step on Antigravity. It is in English and
  takes at most 2048 bytes.

  Scenario: The notice says which task, which files and where to read its changes
    Given the task "Refund limits" on the branch "refund-limits", which clashes with "t2" in "src/refunds.rs" and "src/limits.rs"
    When the agent of "t2" gets the notice
    Then it holds the title "Refund limits", the branch "refund-limits", the path of its worktree and the 2 files
    And it says that joining both now would conflict in those files, that the other worktree is only to read, and to take it into account and go on

  Scenario: A task whose worktree was released is read from its branch
    Given the task "Refund limits", which clashes with "t2" and whose worktree was released
    When the agent of "t2" gets the notice
    Then it holds the branch and the commit to read, and no path of a worktree

  Scenario: What does not fit is counted
    Given 5 tasks that clash with "t2" in 60 files each
    When the agent of "t2" gets the notice
    Then it takes at most 2048 bytes and names the 5 tasks
    And for each task the files it lists, each whole, and the number it says are left out add up to 60

  Scenario: The rules of the part and a clash arrive together
    Given an agent that was told neither the rules of "refunds" nor of a clash
    When it changes a file of "refunds" in which it clashes with "t1"
    Then the text added to that call holds the notice of the rules, as it is without a clash, and then the notice of the clash

  Scenario Outline: The notice reaches the agent of each provider
    Given a <provider> task that clashes with "t1"
    When its agent runs a shell command and goes on
    Then the notice of the clash reaches it once, <where>

    Examples:
      | provider    | where                             |
      | Claude      | with the outcome of that command  |
      | Codex       | with the outcome of that command  |
      | Antigravity | before the next step of the model |
