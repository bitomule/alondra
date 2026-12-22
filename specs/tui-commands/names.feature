@spec:tui-commands.names
Feature: Commands in the user's language
  Every screen the command line opens has a Spanish name and an English one, and both work in
  either language. The help lists the names of the user's language only, so it never mixes the two.

  @id:both-names-open-the-screen @unit
  Scenario Outline: The Spanish and the English name open the same screen
    Given the TUI in <language>
    When the user types ":<name>" and presses Enter
    Then the screen "<screen>" is shown

    Examples:
      | language | name      | screen    |
      | Spanish  | bandeja   | Bandeja   |
      | Spanish  | tareas    | Tareas    |
      | Spanish  | ajustes   | Ajustes   |
      | Spanish  | métricas  | Métricas  |
      | Spanish  | informe   | Informe   |
      | Spanish  | inbox     | Bandeja   |
      | Spanish  | tasks     | Tareas    |
      | English  | inbox     | Inbox     |
      | English  | tareas    | Tasks     |

  @id:help-in-one-language @unit
  Scenario Outline: The help lists the commands of one language
    Given the TUI in <language>
    When the help is shown
    Then the command line's entry reads "<entry>"

    Examples:
      | language | entry                                                                  |
      | Spanish  | línea de órdenes: :q :bandeja :tareas :ajustes :métricas :informe :<número> |
      | English  | command line: :q :inbox :tasks :settings :metrics :report :<number>   |
