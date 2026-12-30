@spec:delivery-card.ignored-files @bazel
Feature: Ignored files take one grey line
  Files the project ignores, generated files and records nobody writes by hand, never
  fill the card. Their total takes one grey line at the end of the section "Specs", so
  the reviewer knows the change touched them without reading their names. A delivery
  recorded before this change still shows what it recorded.

  @id:ignored-total
  Scenario Outline: The total of ignored files
    Given a final delivery whose commit changed <count> ignored files
    When its card is drawn in <language>
    Then the section "Specs" ends with the grey line "<line>"
    And it names none of those files

    Examples:
      | count | language | line                                          |
      | 530   | Spanish  | Además, 530 archivos ignorados por las specs. |
      | 1     | Spanish  | Además, 1 archivo ignorado por las specs.     |
      | 530   | English  | Also 530 files the specs ignore.              |

  @id:nothing-ignored
  Scenario: A delivery that changed no ignored file
    Given a final delivery whose commit changed no ignored file
    When its card is drawn
    Then the section "Specs" holds no line about ignored files

  @id:older-delivery-kept
  Scenario: A delivery recorded before ignored files were counted
    Given a final delivery recorded with 200 files outside the task's components and no count of ignored files
    When its card is drawn in Spanish
    Then it shows the warning "200 archivos cambiados fuera de los componentes de las specs de la tarea: ninguna spec dice qué hacen."
    And it names the 200 paths, and no part of the card says how many more there are
