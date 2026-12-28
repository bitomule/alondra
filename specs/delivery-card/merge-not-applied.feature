@spec:delivery-card.merge-not-applied
Feature: The card of a pull request says why the last merge was not applied
  When the user accepted a pull request, it was not merged and it comes back on a new card, that card
  says that the merge the user pressed was not applied and why, so the user never presses the same
  button twice without knowing what happened. Only the latest merge the user accepted counts. The
  line goes away once a new merge is accepted.

  @unit
  Scenario Outline: The card that comes back names the reason of the last merge
    Given the user accepted pull request 7, that merge stopped standing because of <reason>, and its node delivered it again
    When the new card of pull request 7 is drawn in <language>
    Then it has one notice, drawn as a warning, that reads "<line>"

    Examples:
      | reason                                    | language | line                                                                                        |
      | Alondra handing it back: "its checks failed" | Spanish | Tu último merge de la #7 no se aplicó: its checks failed                                   |
      | Alondra handing it back: "its checks failed" | English | Your last merge of #7 was not applied: its checks failed                                   |
      | new commits                               | Spanish  | Tu último merge de la #7 no se aplicó: su rama recibió commits nuevos                       |
      | a new base                                | Spanish  | Tu último merge de la #7 no se aplicó: cambió la rama en la que entra                       |
      | its node delivering it again              | Spanish  | Tu último merge de la #7 no se aplicó: su nodo la entregó de nuevo antes de fusionarla      |
      | its task going back to work               | Spanish  | Tu último merge de la #7 no se aplicó: su tarea volvió al trabajo antes de fusionarla       |

  @unit
  Scenario: A card whose pull request had no merge taken away has no such line
    Given a delivery of pull request 7 the user has not accepted before
    When its card is drawn in Spanish
    Then no notice of the card says "no se aplicó"
