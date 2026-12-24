@spec:tui-quit.keys
@decision:q-goes-back-and-quits-only-from-the-lists
Feature: q goes back, and leaves the TUI only from the Inbox or Tasks
  q does what Esc does wherever there is something on top of the Inbox or Tasks. Only from those
  two lists does it leave the TUI.

  @id:goes-back @unit
  Scenario Outline: q closes what is on top
    Given the TUI shows <on top>
    When the user presses q
    Then the TUI keeps running
    And it shows <after>

    Examples:
      | on top                                     | after                            |
      | Metrics opened from the Inbox              | the Inbox                        |
      | Metrics with one group picked              | Metrics without that group       |
      | Settings                                   | the list Settings was opened from |
      | the MCP servers opened from Settings       | Settings                         |
      | an account's details                       | Settings                         |
      | the draft of a new account order           | Settings with the order unchanged |
      | the scheduled work opened from Tasks       | Tasks                            |
      | the always allowed rules opened from Tasks | Tasks                            |
      | a document                                 | the list it was opened from      |
      | an open menu of a card                     | the card without the menu        |
      | a confirmation                             | the screen without it, with nothing done |
      | the detail of a card with the focus        | the focus on the list            |
      | a screen opened from a link of a card      | the screen before it             |

  @id:quits-from-the-lists @unit
  Scenario Outline: q leaves the TUI from a list
    Given the TUI shows <list> with the focus on the list and nothing on top
    When the user presses q
    Then the TUI exits

    Examples:
      | list      |
      | the Inbox |
      | Tasks     |

  @id:quit-from-anywhere @unit
  Scenario Outline: Some ways out leave from any screen
    Given the TUI shows <screen>
    When the user <action>
    Then the TUI exits

    Examples:
      | screen     | action                          |
      | Metrics    | presses Ctrl-c                  |
      | Settings   | runs the command ":quit"        |
      | a document | runs the command ":quit"        |
      | a document | runs the command ":qa"          |

  @id:colon-q-is-q @unit
  Scenario Outline: The command ":q" does what the q key does
    Given the TUI shows <screen>
    When the user runs the command ":q"
    Then <result>

    Examples:
      | screen     | result                                        |
      | Metrics    | the TUI keeps running and Metrics is closed   |
      | a document | the TUI keeps running and the document closes |
      | the Inbox  | the TUI exits                                 |

  @id:letter-when-typing @unit
  Scenario: In a text box q is a letter
    Given the user is writing a new request
    When the user types "q"
    Then the text box holds "q"
    And the TUI keeps running

  @id:help-says-what-q-does @unit
  Scenario: The help says what q does on each screen
    Given the TUI in Spanish on Metrics
    When the help is shown
    Then the entry of q reads "volver"
    And on the Inbox with nothing on top the entry of q reads "salir"
