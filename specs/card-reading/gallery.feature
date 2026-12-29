@spec:card-reading.gallery
@decision:card-detail-order
Feature: Every Done, Problem and Permission card has a capture in each client
  Alondra builds one catalog with the detail of every card type of the three families the user
  reads most: Done (a request finished, tasks created, an answer told), Problem (a task stopped,
  cannot start or cannot close, a node stopped, the Mac, an account or a connector holds work) and
  Permission (a command a node asks to run). Cards about spec changes, decisions, plan approvals,
  results and questions are not in it: their own specs describe them. Each card in the catalog is
  the daemon's own view of it, in English and in Spanish, about a task whose title is as long as a
  task title can be. The gallery draws that catalog in the TUI, on iPhone and on Mac, in light and
  dark, so a change to any card shows before and after on every client.

  @id:catalog-holds-every-type @bazel
  Scenario: The catalog holds every card type of the three families in both languages
    Given the card types of kind problem, the cards of a node that stopped, the done notices and the permission cards
    When the card catalog is built
    Then it holds the detail of each of those types in English and in Spanish

  @id:new-type-joins-the-catalog @bazel
  Scenario: A card type of the three families missing from the catalog fails with its name
    Given a card type of kind problem that the catalog does not build
    When the card catalog is built
    Then the build fails naming that card type

  @id:longest-task-title @bazel
  Scenario: The catalog names its tasks with the longest title a task can have
    Given a task titled with 80 characters, the most a task title holds
    When the catalog builds a card about that task
    Then the detail of that card holds the 80 characters whole

  @id:captures-in-three-clients @capture
  Scenario: Each card of the catalog is captured in the TUI, on iPhone and on Mac
    Evidence: docs/captures/card-gallery/*.png
    Criteria: there is one sheet of captures per client, appearance and language, twelve in all, and each sheet holds every card of the catalog
    Criteria: each capture shows the whole detail as that client draws it from the daemon's view, with nothing cut by the capture
    Given the card catalog
    When the gallery is drawn
    Then each card has a capture in the TUI, on iPhone and on Mac, in light and dark, in English and in Spanish
    And the captures of one client, appearance and language are joined in one sheet
