@spec:task-screens.detail-without-internal-ids
@decision:task-screens-name-things-by-title @bazel
Feature: The detail of a task names things by their title
  The detail of a task says what the user knows: titles, states, the project. It never shows the
  folder of its worktree, a line saying its node closed as it should, a branch or a commit. Another
  task a reason names is shown by its title. The branch and the commit stay in the view of the pull
  request. It is the same on every client, because the detail is built once for all of them.

  @id:no-folder
  Scenario Outline: The detail shows no folder
    Given a task working in the folder "t-fix-crash" of the project "app"
    When its detail is shown on <client> in Spanish
    Then none of its facts is labelled "Carpeta"
    And its options have the fact "Proyecto" with the value "app"

    Examples:
      | client |
      | TUI    |
      | iPhone |
      | Mac    |

  @id:no-line-for-a-node-that-closed
  Scenario Outline: A task that ended says how its node ended only when the user chose it
    Given a task that ended <ending> and whose node <node>
    When its detail is shown in Spanish
    Then its lines under the state are "<lines>"

    Examples:
      | ending    | node                 | lines                           |
      | done      | closed               |                                 |
      | cancelled | was already closed   |                                 |
      | done      | was kept by the user | nodo abierto: elegiste dejarlo  |

  @id:other-task-by-title
  Scenario Outline: A task named in a reason is shown by its title
    Given the task "t-new" titled "Fix the crash on launch"
    And a task cancelled with the reason "<reason>"
    When its detail is shown in <language>
    Then its reason reads "<shown>"

    Examples:
      | reason                | language | shown                                    |
      | continúa en t-new     | Spanish  | continúa en «Fix the crash on launch»    |
      | continues in t-new    | English  | continues in “Fix the crash on launch”   |
      | continúa en t-missing | Spanish  | continúa en t-missing                    |

  @id:commit-without-its-hash
  Scenario: A commit given as evidence is named without its hash
    Given a delivery waiting for the user whose plan point 1 has the commit "0123456789abcdef0123" as evidence
    When the task's detail is shown in Spanish
    Then the evidence of point 1 reads "Commit"
    And no text of the detail contains "0123456"

  @id:branch-stays-in-the-pull-request
  Scenario: The branch is shown in the pull request's own view
    Given a task with the pull request #693 from the branch "fix-crash" into "main"
    When the pull request's view is shown in Spanish
    Then it has the fact "Rama" with the value "fix-crash"

  @id:no-branch-in-the-detail
  Scenario Outline: The detail of a task with a pull request does not name its branch
    Given a task with the pull request #693 from the branch "fix-crash" into "main"
    When the task's detail is shown on <client> in Spanish
    Then it lists the pull request #693
    And no text of the detail contains "fix-crash", and none of its facts is labelled "Rama"

    Examples:
      | client |
      | TUI    |
      | iPhone |
      | Mac    |
