@spec:new-request-composer.labels
Feature: The TUI's composer speaks the user's language
  Every label and value of the new request composer in the TUI is in the user's language, the same
  words the iPhone and the Mac show, and an empty field says so in the form that agrees with it.

  @id:pr-handling @unit
  Scenario Outline: The field for pull requests in the reader's language
    Given the new request composer in the TUI in <language>
    When pull requests are set to <choice>
    Then the composer has the field "PRs" with the value "<value>"

    Examples:
      | language | choice           | value             |
      | Spanish  | review each one  | Revisar cada una  |
      | Spanish  | auto-merge       | Merge automático  |
      | English  | review each one  | Review each one   |
      | English  | auto-merge       | Auto-merge        |

  @id:empty-field-agrees @unit
  Scenario Outline: An empty field says so in the form that agrees with it
    Given the new request composer in the TUI in <language>
    When no project and no issue are chosen
    Then the field "<field>" has the value "<value>"

    Examples:
      | language | field       | value    |
      | Spanish  | Proyecto    | ninguno  |
      | Spanish  | Incidencia  | ninguna  |
      | English  | Project     | none     |
      | English  | Issue       | none     |
