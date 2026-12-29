@spec:state-machines.review
Feature: Every change of state is reviewed and its document is checked against the code
  A change to the code that holds the state of tasks, nodes, the store, the providers or the relay
  is reviewed against "docs/architecture/state-machines-review.md", and
  "docs/architecture/state-machines.md" is checked against the code by "tools/state_inventory.py",
  which runs offline and gives the same answer for the same tree. The check is the Bazel test
  "//tools:state_inventory_test", which lists the sources as its data, so a change to one of them runs
  that test and reopens no rule. The only judgment reads the review document and its table of
  exceptions, "tools/state_inventory_exempt.tsv". The inventory document is never judged: what it says about the code that a program can compare is
  compared, and a place in the code is named by its file and its symbol (a function, a type or a
  constant), never by a line number, so the name stays true when the code around it moves.

  @id:every-state-answers-seven-questions @agent
  Scenario: Every changed piece of state answers the seven questions
    Criteria: it asks of every changed piece of state its seven questions: one source of truth, allowed transitions, no state without a way out, old answers not applied again, what survives a restart, concurrency, and time decides nothing a fact should decide
    Criteria: it asks that each answer names the file and symbol of the changed tree that show it
    Criteria: it asks that no finding the change introduces is left unfixed
    Given the review document "docs/architecture/state-machines-review.md"
    When it is read with "tools/state_inventory_exempt.tsv"
    Then it asks of every changed piece of state its seven questions: one source of truth, allowed transitions, no state without a way out, old answers not applied again, what survives a restart, concurrency, and time decides nothing a fact should decide
    And it asks that each answer names the file and symbol of the changed tree that show it
    And it asks that no finding the change introduces is left unfixed

  @id:blocks-match-the-code @bazel
  Scenario: The blocks of the document and the code say the same
    Given the inventory with one "toml state-machine" block per section, one "state-files" block and one "timers" block
    When the check runs over the production code
    Then it fails naming each section without a block, each symbol a block names that its file does not define, each declared variant its enum lacks, each state file, table, time constant or state enum the code has and the blocks lack, and each declared transition that joins a state to nothing
    And with the code and the blocks in agreement it passes

  @id:citations-name-file-and-symbol @bazel
  Scenario: A place in the code is cited by its file and symbol, and the citation resolves
    Given the inventory cites "crates/domain/src/lifecycle.rs::TaskLifecycle" in a sentence
    When the check runs
    Then it passes when that file exists and defines that symbol
    And it fails naming the line of the inventory when the file does not exist, when the file does not define the symbol, or when the sentence cites a line of a file such as "lifecycle.rs:N"
    And the same result comes with the same tree, on any machine and at any time
