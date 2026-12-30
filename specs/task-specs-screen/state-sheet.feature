@spec:task-specs-screen.state-sheet
@decision:specs-are-edited-as-sheets
Feature: The states of something are edited as a table, with their drawing
  A state machine is edited as two short lists: its states, and what can happen, with where it can
  happen and where it leaves things. The drawing under them follows what is written. A name is
  shown with spaces and kept with hyphens, as Probata asks. A new state machine is asked of the
  agent, or written as text.

  Background:
    Given the state machine "Order" of "billing" with the states "paid", where it starts, "part-refunded" and "refunded", where it ends, and the events "refund-part", from "paid" and "part-refunded" to "part-refunded" with the guard "money is left after it", and "refund-rest", from "paid" and "part-refunded" to "refunded"
    And its sheet open in the terminal in Spanish

  @bazel
  Scenario: The sheet lists the states and what can happen
    When the sheet is drawn
    Then «Estados» holds "paid" with «empieza aquí», "part refunded", and "refunded" with «termina aquí»
    And «Qué puede pasar» is a table with the columns «Qué pasa», «Desde», «Queda en» and «Solo si», and the rows "refund part" and "refund rest"
    And under «Así queda» is the drawing the map shows for that state machine

  @bazel
  Scenario Outline: The table is edited by choosing and writing
    When the user <does>
    Then the file holds <change>, the rest of it byte for byte, and the drawing shows it

    Examples:
      | does                                                              | change                                                                     |
      | adds the state "on hold" with «+ otro estado»                     | "on-hold" among the states                                                 |
      | chooses «Termina aquí» on "part refunded"                         | "part-refunded" as a final state                                           |
      | changes the name "part refunded" to "partly refunded"             | "partly-refunded" among the states and in the three places the events name it |
      | opens «Desde» of "refund rest" and unmarks "paid"                 | "refund-rest" from "part-refunded" only                                    |
      | opens «Queda en» of "refund part" and chooses "refunded"          | "refund-part" to "refunded"                                                |
      | adds "cancel" with «+ otra cosa que puede pasar», from "paid" to "refunded" | the event "cancel", from "paid" to "refunded"                     |
      | empties «Solo si» of "refund part"                                | "refund-part" without a guard                                              |

  @bazel
  Scenario: The lists offer only the states there are
    When «Queda en» is opened on "refund part"
    Then the list holds "paid", "part refunded" and "refunded", the second marked as the current one, and nothing else

  @bazel
  Scenario Outline: A state that is used is not taken out by accident
    When the state <state> is taken out
    Then <result>

    Examples:
      | state                                          | result                                                                                                       |
      | "refunded"                                     | it asks «¿Quitar «refunded» y lo que lleva a él?», and once confirmed the file holds neither it nor "refund-rest" |
      | "on hold", which nothing names                 | it is taken out without asking, and Ctrl+Z brings it back                                                    |

  @bazel
  Scenario Outline: What is wrong with the states is said with a way out
    Given <problem>
    When the sheet is drawn
    Then beside <place> reads <says>, with <fixes>

    Examples:
      | problem                                                | place              | says                                                 | fixes                                                          |
      | no state marked as the start                           | «Estados»          | «Falta decir en qué estado empieza»                  | «Elegir el estado inicial»                                     |
      | an event that ends in "refundd", which is no state     | its «Queda en»     | «No hay ningún estado «refundd»»                     | «Usar «refunded»» and «Elegir otro estado»                     |
      | the state "on-hold", which nothing leads to            | "on hold"          | «Nada lleva a este estado»                           | «Añadir lo que lleva a él» and «Quitarlo»                      |
      | the state "on-hold", not final, which nothing leaves   | "on hold"          | «De este estado no se sale»                          | «Añadir lo que lo saca de ahí» and «Marcar que termina aquí»   |

  @bazel
  Scenario: Comments and settings of the file stay
    Given a file with a comment over the events, a "depends" list and another state machine
    When an event of "Order" is changed
    Then the comment, the list and the other state machine are in the file byte for byte
