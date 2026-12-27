@spec:task-screens.background-words
Feature: The words Alondra writes about work in the background are in the reader's language
  The detail of a task lists what its node runs in the background: subagents and commands. The
  words Alondra writes there are in the reader's language: a command is «Comando» and the badge
  counts «comandos». A subagent shows its own description and its model, never the raw name of its
  kind. What the agent itself wrote (a description, a command) is shown as it wrote it.

  @id:command-kind @unit
  Scenario Outline: A command in the background is named in the reader's language
    Given a task whose node runs the command "make test" in the background
    When its detail is shown in <language>
    Then the row "make test" in "<section>" has the subtitle "<kind>"

    Examples:
      | language | section            | kind     |
      | Spanish  | En segundo plano   | Comando  |
      | English  | In the background  | Command  |

  @id:badge-counts @unit
  Scenario Outline: The badge counts subagents and commands in the reader's language
    Given a task whose node runs <subagents> subagents and <commands> commands in the background
    When its row is shown in <language>
    Then its background badge reads "<badge>"

    Examples:
      | subagents | commands | language | badge                    |
      | 1         | 2        | Spanish  | 1 subagente · 2 comandos |
      | 0         | 1        | Spanish  | 1 comando                |
      | 2         | 1        | English  | 2 subagents · 1 command  |

  @id:subagent-without-its-kind @unit
  Scenario: A subagent shows its description and model, not its kind
    Given a task whose node runs the subagent "Trace the texts" of kind "general-purpose" on Sonnet
    When its detail is shown in Spanish
    Then its row in "Subagentes" reads "Trace the texts" with the subtitle "Sonnet"
