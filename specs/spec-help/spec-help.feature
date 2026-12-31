@decision:the-apps-carry-the-probata-of-alondra
Feature: Spec help
  What the iPhone and Mac apps know about the spec files of a project while someone changes them:
  the problems, what can be written at a place, what a name means and where it is declared, and the
  elements the project is made of. The apps carry the Probata library for it, the one the terminal
  uses, and work on the texts Alondra gave them: they read no file of the project and ask Alondra
  for nothing.

  No screen uses it yet. It is made for an editor of elements and forms as well as for one of text:
  a problem says the element it belongs to, and the elements come with what their forms would show.

  Rule: What it says

    @bazel
    Scenario: The apps find the problems the terminal finds
      Given the broken example projects the terminal's editor is tested with
      When the iPhone, the Mac and the terminal check the same texts, in English and in Spanish
      Then the three give the same problems in the same order, each with the same file, line, code and sentence

    @bazel
    Scenario Outline: A problem says the element it belongs to
      Given a project whose component "billing" has the rule "billing/part", the machine "billing/Order" and the decision "billing/hold-payments"
      When <broken>
      Then its problem names <element>

      Examples:
        | broken                                                        | element                                                       |
        | the rule "billing/part" loses its "Then"                      | the element "billing/part"                                    |
        | a transition of "billing/Order" goes to a state it lacks      | the element "billing/Order"                                   |
        | the decision "billing/hold-payments" replaces one nobody made | the element "billing/hold-payments"                           |
        | the ".feature" file cannot be read as Gherkin                 | its file and its line, and says that it belongs to no element |

    @bazel
    Scenario Outline: The apps offer what the terminal offers
      Given an example project with the decision "hold-payments" and a cursor after <typed>
      When the iPhone, the Mac and the terminal are asked what can be written there, in English and in Spanish
      Then the three offer the same names in the same order, <offered> among them, each with the same words for what it is

      Examples:
        | typed                        | offered         |
        | "@" over a scenario          | "decision:"     |
        | "@decision:" over a scenario | "hold-payments" |
        | "[[" in a step               | "refunds"       |

    @bazel
    Scenario: A name is explained and leads to where it is declared
      Given an example project with "@decision:hold-payments" over a scenario
      When the iPhone, the Mac and the terminal are asked about that name, in English and in Spanish
      Then the three give the same explanation, with its title and its status
      And the three give the file "specs/billing/adr/hold-payments.md" and the same line of it as the place that declares it

    @bazel
    Scenario Outline: Accents and emoji before the cursor move nothing
      Given a step that reads <step> with the cursor at its end
      When the apps are asked what can be written there
      Then they offer the same names as after "When a payment [["

      Examples:
        | step                     |
        | "When el camión pagó [[" |
        | "When 👩‍👩‍👧 pays 🇪🇸 [["    |

    @bazel
    Scenario: The help says which Probata it carries
      When an app asks the help for its version
      Then it gives the version of Probata the terminal built from the same code gives

  Rule: The elements of a project

    @bazel
    Scenario: A project comes as the elements an editor shows
      Given a project with a component that has a rule with a rule under it, a rule with examples, a machine and two decisions, one replaced by the other
      When its elements are asked for
      Then each rule comes with its title, the rule it is under, its description, its "Given", "When" and "Then", its examples as rows and columns, what proves it and the decisions it rests on
      And the machine comes with its states, the initial and the final ones marked, and its transitions
      And each decision comes with its title, its status and its text, and the replaced one names the one that replaces it
      And every element comes with the file and the line that declare it, and every text as its author wrote it

    @bazel
    Scenario: A file that cannot be read leaves the others whole
      Given a project of 3 components, one of them in a ".feature" file that cannot be read as Gherkin
      When its elements are asked for
      Then the elements of the other 2 components come whole, and the problems name the file that cannot be read

  Rule: Writing never waits

    @bazel
    Scenario: The screen goes on while a check runs
      Given a check that is held until the test releases it
      When the app does 100 pieces of work on its main thread and asks what can be written at the cursor
      Then the 100 are done and the names are offered, from the last check that ended, before the release

    @bazel
    Scenario: Many changes during a check end in one check more
      Given a check that is held until the test releases it
      When 100 more versions of a text arrive and then it is released
      Then exactly one more check runs, on the last version, and the app receives only the result of that one

    @bazel
    Scenario: A failure inside Probata leaves the app running
      Given a check during which Probata stops with a failure of its own
      When the app waits for its result
      Then it receives that the check could not be done, and the next check of a good project gives its result

    @bazel
    Scenario: A closed project gives its memory back
      Given a project that was checked 50 times
      When the app closes it
      Then the help keeps 0 projects in memory

    @bazel
    Scenario: The help and the connection to the Mac share one program
      Given one program with the library that connects the apps to the Mac and the one that gives the help
      When it opens a connection and checks a project
      Then both answer
