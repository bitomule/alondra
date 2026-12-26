@spec:edit-notice.changes
@decision:the-daemon-tells-an-agent-the-rules-once
Feature: Which changes count
  A change counts when the agent makes it, with its edit tool or with a shell command. After a shell
  command Alondra compares what git sees in the checkout with what it saw before. Files that git
  brings from others, as a rebase does, are not the agent's changes. The specs that apply are those
  of the checkout the file is in. Where there are no specs Probata reads, nothing is said.

  @id:shell-command @unit
  Scenario: A file changed by a shell command counts
    Given an agent that got no notice
    When it runs a shell command that writes "src/refunds.rs", a file of "refunds"
    Then the notice of "refunds" comes right after that command

  @id:failed-command @unit
  Scenario: A shell command that fails after changing a file counts
    Given an agent that got no notice
    When it runs a shell command that writes "src/refunds.rs" and exits with code 1
    Then the notice of "refunds" comes right after that command

  @id:committed-by-command @unit
  Scenario: A command that changes a file and commits it counts
    Given an agent that got no notice
    When one shell command writes "src/refunds.rs" and commits it
    Then the notice of "refunds" comes right after that command

  @id:brought-by-git @unit
  Scenario: Files a rebase brings do not count
    Given a branch with one commit that changes "README.md", which no spec covers
    And a remote base with a newer commit that changes "src/refunds.rs"
    When the agent rebases the branch on that base and then changes "src/refunds.rs", each with a shell command
    Then the rebase adds no notice and the change adds the notice of "refunds"

  @id:already-changed @unit
  Scenario: What was changed before the session does not count
    Given a checkout where "src/refunds.rs" already had uncommitted changes when the session started
    When the agent runs a shell command that changes only "src/invoices.rs", a file of "invoices"
    Then it gets a notice of "invoices" alone

  @id:reading @unit
  Scenario: Reading a file says nothing
    When an agent reads "src/refunds.rs" with its read tool and with a shell command
    Then the outcome of each call is the same as without the notice

  @id:edit-that-fails @unit
  Scenario: An edit that does not happen says nothing
    Given an agent that got no notice
    When its edit of "src/refunds.rs" fails and the file stays as it was, and then a second edit works
    Then only the second edit adds the notice of "refunds"

  @id:new-file @unit
  Scenario: A new file counts by what it says it implements
    When an agent creates "src/refund_notes.rs" with a line that says it implements "refunds"
    Then it gets the notice of "refunds"

  @id:nothing-to-say @unit
  Scenario Outline: Where Probata has nothing to say, neither does Alondra
    Given <place>
    When an agent changes it
    Then the outcome of the call is the same as without the notice, and the log gets no line about it

    Examples:
      | place                                                    |
      | a file no spec covers, in a project Probata reads        |
      | a file of a project without "alondra.toml"               |
      | a file of a project whose specs are turned off           |
      | a file of a project whose specs use Alondra's own engine |
      | a file outside any git checkout                          |

  @id:other-checkout @unit
  Scenario: A file in another checkout follows the specs of that checkout
    Given a subagent that works in its own worktree, where "refunds" has 4 rules and in the main one 3
    When it changes "src/refunds.rs" there
    Then its notice says that "refunds" has 4 rules
