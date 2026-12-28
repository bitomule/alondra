@spec:node-veto.refusals
@decision:the-node-veto-runs-in-the-host
@decision:agents-use-the-tools-and-people-the-terminal
Feature: What a node may never run
  A node, its subagents and the orchestrator share the user's account on the Mac. A few tool calls
  are refused to them whatever an allow rule or the permission mode says: running the installed
  "alondra" or "alondra-spec", acting as the user through any copy of the CLI, writing to Alondra's databases with sqlite3, touching the user's signing key, reading
  other apps' data and walking the whole disk or home folder. Each refusal says what to do instead.
  The rules live only in the hosts, checked against one list of cases, so the daemon keeps no host
  of a release that came before them.

  @id:user-commands @unit
  Scenario Outline: The CLI commands that act as the user are refused in every copy of the program
    Given a Bash call with the command "<command>"
    When the node veto checks it
    Then it is refused with "Agents do not answer cards, send messages, manage devices or restart the orchestrator from the terminal: they act as the user. Use your Alondra tools (ask, present_result) instead."

    Examples:
      | command                                                |
      | alondra --no-input answer t-1 yes                      |
      | bazel-bin/crates/alondra/alondra send t-1 hello        |
      | bazelisk run //crates/alondra:alondra -- device list   |
      | .scratch/sandbox/bin/alondra orchestrator restart      |

  @unit
  Scenario Outline: The installed programs are refused however they are called
    Given a Bash call with the command "<command>"
    When the node veto checks it
    Then it is refused with "Agents do not run the installed Alondra programs: use your Alondra tools. spec_validate says what is left to validate, spec_run runs the pending tests, record_validation records a judgment, spec_rules and spec_view read the specs, open_cards and task_context show your task, and the orchestrator has tasks_in_progress, node and machine. The program built from your worktree, under bazel-bin, does run."

    Examples:
      | command                                              |
      | alondra                                              |
      | alondra status                                       |
      | alondra doctor --json                                |
      | alondra-spec validate                                |
      | /opt/homebrew/bin/alondra spec run                   |
      | ~/.local/bin/alondra-spec run billing                |
      | cd /Users/ana/work/site && alondra spec run          |
      | ALONDRA_LANG=es alondra spec validate --json         |
      | env ALONDRA_LANG=es timeout 60 alondra spec validate |
      | sh -c 'cd /Users/ana/work/site && alondra spec run'  |
      | echo "$(alondra status)"                             |

  @unit
  Scenario Outline: The installed programs are refused in a command handed to Alondra
    Given a run_command call with one command whose arguments are <arguments>
    When the node veto checks it
    Then it is refused with the refusal text of the installed programs
    And no command starts

    Examples:
      | arguments                                                 |
      | "alondra", "spec", "run"                                  |
      | "/opt/homebrew/bin/alondra-spec", "run"                   |
      | "sh", "-c", "cd /Users/ana/work/site && alondra spec run" |

  @unit
  Scenario Outline: The program built from the worktree and the sandbox's run
    Given a Bash call with the command "<command>"
    When the node veto checks it
    Then it lets the call go on

    Examples:
      | command                                                            |
      | bazel-bin/crates/alondra/alondra spec validate                     |
      | /Users/ana/work/app/bazel-bin/crates/alondra/alondra-spec validate |
      | bazelisk run //crates/alondra:alondra -- status                    |
      | .scratch/sandbox/bin/alondra status                                |
      | $SANDBOX_DIR/bin/alondra status                                    |

  @unit
  Scenario Outline: A command that only names Alondra runs
    Given a Bash call with the command "<command>"
    When the node veto checks it
    Then it lets the call go on

    Examples:
      | command                                  |
      | cd ~/Projects/alondra && git status      |
      | git commit -m 'Read alondra status once' |
      | grep -rn 'alondra spec run' docs         |
      | ls /opt/homebrew/bin/alondra             |

  @id:writable-database @unit
  Scenario: sqlite3 without read-only mode on Alondra's databases is refused
    Given a Bash call with the command "sqlite3 ~/.alondra/domain.db 'delete from tasks'"
    When the node veto checks it
    Then it is refused with "Open Alondra's databases with `sqlite3 -readonly`: writing to them with sqlite3 skips the rules the daemon keeps its tasks and cards consistent with."

  @id:read-only-database @unit
  Scenario: sqlite3 in read-only mode on Alondra's databases runs
    Given a Bash call with the command "sqlite3 -readonly ~/.alondra/domain.db .tables"
    When the node veto checks it
    Then it lets the call go on

  @id:signing-key @unit
  Scenario: The user's signing key is refused to every tool
    Given a Read call of the file "/Users/ana/.alondra/tui-key.pem"
    And a Bash call with the command "cat ~/.alondra/tui-key.pem"
    When the node veto checks each
    Then each is refused with "Nodes cannot touch the user's signing key."

  @id:app-data @unit
  Scenario: Other apps' data is refused
    Given a Bash call with the command "ls ~/Library/Containers/com.example.notes"
    And a Read call of the file "/Users/ana/Library/Group Containers/group.example/data.db"
    When the node veto checks each
    Then each is refused with "Nodes do not read other apps' data in ~/Library/Containers or ~/Library/Group Containers: macOS asks the user for permission every time."

  @id:disk-walk @unit
  Scenario: Walking the whole disk or home folder is refused
    Given a Bash call with the command "find ~ -name '*.xcodeproj'"
    And a Grep call whose path is "/"
    When the node veto checks each
    Then each is refused with "Do not search or measure the whole disk or home folder: walking it makes macOS ask the user to let Alondra read other apps' data. Search your worktree or the exact folder (node_modules, Bazel's output base), find a file by name with `mdfind`, and check free space with `df`."

  @id:monitor-like-bash @unit
  Scenario: A command run with Monitor is checked like a Bash command
    Given a Monitor call with the command "find / -name alondrad.log"
    When the node veto checks it
    Then it is refused with the same text as the disk walk

  @id:ordinary-calls @unit
  Scenario: Ordinary work runs
    Given a Bash call with the command "make test"
    And a Bash call with the command "find . -name '*.rs'"
    And a Read call of the file "/Users/ana/Projects/app/README.md"
    When the node veto checks each
    Then it lets each call go on

  @id:same-answers @unit
  Scenario: Every case of the shared list gets the answer it names
    Given the shared list of cases, each a tool, its input and the refusal text it expects or none
    When the node veto checks every case
    Then it answers exactly the refusal text each case names, and lets every case without one go on

  @id:hosts-before-the-veto @unit
  Scenario: A host of a release before the veto is not kept
    Given a live Claude host of release "0.3.89", a Codex host of release "0.3.90" and an Antigravity host of release "0.3.104"
    And a live Claude host of release "0.3.90", a Codex host of release "0.3.91" and an Antigravity host of release "0.3.105"
    When the daemon decides whether to keep each
    Then it refuses each of the first three, naming "0.3.90", "0.3.91" and "0.3.105" as the oldest release it keeps
    And it keeps each of the last three
