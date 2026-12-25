@spec:program-updates.versions
@decision:programs-are-updated-by-their-own-updater
Feature: Alondra knows which new version each program can get
  Claude Code, Codex and Antigravity are programs of the user's that Alondra runs. Every 6 hours,
  with the search for Alondra releases, each Mac asks for the newest version its own kind of install
  can receive, and only for the programs it has. It compares it with the installed one and says what
  it brings, from the models the catalog says need it. It is a notice in Settings and one quiet line,
  never a card nor a notification. A version the catalog marks as failing is never offered. When
  Alondra cannot know the newest version it says so instead of guessing.

  @id:asks-where-the-install-gets-it @unit
  Scenario Outline: The newest version is the one that kind of install receives
    Given <program> installed with <install>
    When its newest version is asked for
    Then the only request for it is a GET to "<address>"

    Examples:
      | program     | install                                            | address                                                                                            |
      | Claude Code | its own installer, on the channel "latest"         | https://downloads.claude.ai/claude-code-releases/latest                                            |
      | Claude Code | its own installer, on the channel "stable"         | https://downloads.claude.ai/claude-code-releases/stable                                            |
      | Claude Code | npm                                                | https://registry.npmjs.org/-/package/@anthropic-ai/claude-code/dist-tags                           |
      | Claude Code | the Homebrew cask "claude-code"                    | https://formulae.brew.sh/api/cask/claude-code.json                                                 |
      | Claude Code | the Homebrew cask "claude-code@latest"             | https://formulae.brew.sh/api/cask/claude-code@latest.json                                          |
      | Codex       | its own installer                                  | https://releases.openai.com/codex/channels/latest                                                  |
      | Codex       | npm                                                | https://registry.npmjs.org/-/package/@openai/codex/dist-tags                                       |
      | Codex       | Homebrew                                           | https://formulae.brew.sh/api/cask/codex.json                                                       |
      | Antigravity | its own installer, on a Mac with Apple silicon     | https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/darwin_arm64.json  |
      | Antigravity | Homebrew                                           | https://formulae.brew.sh/api/cask/antigravity-cli.json                                             |

  @id:offered-only-when-newer @unit
  Scenario Outline: Only a newer release is offered
    Given Codex <installed> installed and <newest> as the newest its install can receive
    When the check ends
    Then Codex is <offer>

    Examples:
      | installed | newest           | offer                |
      | 0.163.0   | 0.180.0          | offered 0.180.0      |
      | 0.180.0   | 0.180.0          | shown as up to date  |
      | 0.181.0   | 0.180.0          | shown as up to date  |
      | 0.99.0    | 0.100.0          | offered 0.100.0      |
      | 0.180.0   | 0.181.0-alpha.18 | shown as up to date  |

  @id:homebrew-build-number @unit
  Scenario: The build number Homebrew adds is not part of the version
    Given Antigravity 1.6.4 installed with Homebrew
    When Homebrew answers the version "1.6.4,4620199824064512"
    Then Antigravity is shown as up to date

  @id:names-the-models-it-brings @unit
  Scenario: The notice names the models the new version brings
    Given a catalog where "GPT-9 Nova" needs Codex 0.170.0, "GPT-9 Mini" needs 0.180.0 and "GPT-6.1 Sol" needs 0.160.0
    And Codex 0.163.0 installed and 0.180.0 available
    When the notice is built
    Then the models it brings are "GPT-9 Nova" and "GPT-9 Mini"

  @id:failing-version-is-not-offered @unit
  Scenario: A version the catalog marks as failing is not offered and the reason is said
    Given Codex 0.180.0 installed, 0.181.0 as the newest, and a catalog that marks Codex 0.181.0 as failing because "it cannot resume a session"
    When the check ends
    Then no update of Codex is offered
    And its row reads "0.181.0 is not offered: it cannot resume a session" in English and "La 0.181.0 no se ofrece: it cannot resume a session" in Spanish
    And when 0.181.1 becomes the newest it is offered

  @id:failing-version-installed @unit
  Scenario: A failing version that is already installed warns and stops nothing
    Given Codex 0.181.0 installed and a catalog that marks it as failing because "it cannot resume a session"
    When Settings is opened, "alondra doctor" runs and a Codex task starts
    Then Settings and doctor read "0.181.0 has a known problem: it cannot resume a session" in English and "La 0.181.0 tiene un problema conocido: it cannot resume a session" in Spanish
    And doctor's line is a warning and its exit code is 0
    And the task starts on Codex 0.181.0

  @id:unknown-install @unit
  Scenario: An install Alondra does not know is left to the user
    Given a "codex" on the PATH that is a script of the user's
    When the check runs
    Then no request is sent for Codex and no update is offered
    And its row says that Alondra does not know how it was installed and to update it where it was installed

  @id:only-installed-programs @unit
  Scenario: A program that is not installed is not mentioned
    Given a Mac with Claude Code and with neither Codex nor Antigravity
    When the check runs
    Then the only program asked for and shown is Claude Code

  @id:cannot-know-the-newest @unit
  Scenario Outline: When the newest version cannot be known the last one known stays
    Given Codex 0.163.0 installed and 0.180.0 known as available since yesterday
    When a check runs and <answer>
    Then 0.180.0 is still offered
    And the row says that the last check failed and why
    And with nothing known before, the row reads "Can't tell the newest version" and offers no update

    Examples:
      | answer                            |
      | there is no network               |
      | the server answers 500            |
      | the answer holds no version       |
      | the answer is over 1 MiB          |

  @id:updated-by-hand @unit
  Scenario Outline: A program the user updates by hand stops being offered
    Given Codex 0.180.0 offered over 0.163.0
    When the user installs 0.180.0 in their own terminal and <moment>
    Then Codex reads as up to date with 0.180.0 and the quiet line is gone

    Examples:
      | moment                        |
      | opens "Programs"              |
      | a Codex task starts           |
      | the check of every 6 hours runs |

  @id:quiet @unit
  Scenario: A new version makes no card and no notification
    Given a paired iPhone and an empty inbox
    When a new version of each of the three programs is found
    Then the inbox is empty and no notification has been sent

  @id:one-quiet-line @unit
  Scenario Outline: One quiet line says that there is something to update
    Given <available>
    When the header of the terminal and the "Settings" row of the iPhone and the Mac are built
    Then the line reads "<english>" in English and "<spanish>" in Spanish

    Examples:
      | available                                             | english                      | spanish                       |
      | Codex 0.180.0 available                               | Codex 0.180.0 available      | Codex 0.180.0 disponible      |
      | Codex 0.180.0 and Claude Code 2.1.358 available       | 2 programs can be updated    | 2 programas por actualizar    |
      | Alondra 0.4.0 and Codex 0.180.0 available, in the terminal | ↑ 0.4.0 · alondra update | ↑ 0.4.0 · alondra update      |

  @id:asks-without-personal-data @unit
  Scenario: The requests say nothing of the user
    Given a daemon with accounts, projects and tasks
    When it asks for the newest version of the three programs
    Then each request is a GET with no body and no query, whose only headers of its own are "User-Agent" with "alondrad/" and the version, and "Accept"
