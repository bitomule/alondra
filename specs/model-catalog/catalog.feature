@spec:model-catalog.catalog
@decision:model-data-comes-from-two-public-files
Feature: The model catalog updates itself without a release
  A small file in Alondra's public repository, "catalog/models.toml", says what a provider does not:
  the special name of a model, the price Alondra corrects, the version of Claude Code, Codex or
  Antigravity each model needs, and the versions of those programs known to fail. Each Mac reads it
  from GitHub every 6 hours, together with the search for Alondra releases, checks it and keeps the
  last good copy in Alondra's home. A copy also ships inside Alondra. The file is only data: it
  never runs anything and never chooses the model of a task. A file that is broken, too large,
  written for a later format or older than the one in use changes nothing.

  @id:published-file-is-valid @unit
  Scenario: The catalog of the repository is one Alondra accepts
    Given the file "catalog/models.toml" of the repository
    When it is read with the same check the daemon makes
    Then it is accepted with format 1, a revision of at least 1 and at least one model
    And the copy that ships inside Alondra is that same file

  @id:invalid-catalog-is-refused @unit
  Scenario Outline: A catalog that is not valid is refused with its reason
    Given a catalog that is valid except that <fault>
    When it is read
    Then it is refused with a reason that names "<named>"

    Examples:
      | fault                                                         | named           |
      | the price of "claude-nova-9" has an input of -1               | claude-nova-9   |
      | the price of "claude-nova-9" has an output of 0               | claude-nova-9   |
      | "claude-nova-9" is listed twice                               | claude-nova-9   |
      | the name of "claude-nova-9" is 41 characters long             | claude-nova-9   |
      | the name of "claude-nova-9" holds a line break                | claude-nova-9   |
      | the model "claude-nova-9" needs the version "soon"            | claude-nova-9   |
      | a version known to fail belongs to the program "other"        | other           |
      | it has no revision                                            | revision        |

  @id:new-model-without-a-release @unit
  Scenario: A new model gets its name and price while the same Alondra keeps running
    Given a running daemon whose catalog does not hold "codex/gpt-9-nv", and a finished task on that model that reads "GPT-9 Nv" and "sin precio" in Spanish
    When the published catalog adds "codex/gpt-9-nv" with the name "GPT-9 Nova", an input price of 2 and an output price of 10, and the next check runs
    Then the task's model reads "GPT-9 Nova" and its cost has an amount marked "estimado"
    And the daemon has not restarted and its version is the same

  @id:special-name-first @unit
  Scenario Outline: A model reads with its special name, or with the one its id gives
    Given a catalog that names "claude-nova-9" as "Nova Nine" and says nothing of any other model
    When the name of "<id>" is shown in a task and in the metrics
    Then it is "<name>"

    Examples:
      | id                | name        |
      | claude-nova-9     | Nova Nine   |
      | claude-nova-9[1m] | Nova Nine   |
      | claude-opus-5-6   | Opus 5.6    |
      | claude-opus-5-7   | Opus 5.7    |
      | codex/gpt-6.1-sol | GPT-6.1 Sol |

  @id:unchanged-sends-nothing @unit
  Scenario: A catalog that has not changed is not downloaded again
    Given a saved catalog whose answer carried the ETag "abc"
    When the next check runs and the server answers 304
    Then the request carried "If-None-Match" with "abc"
    And the catalog in use is the same and the time of the last check is now

  @id:last-good-copy-stays @unit
  Scenario Outline: What cannot be used changes nothing
    Given a catalog of revision 7 in use and saved
    When a check runs and <answer>
    Then the catalog in use is still the one of revision 7 and the saved file has the same bytes
    And Settings says "<said>" in English

    Examples:
      | answer                                    | said                                                                              |
      | there is no network                       | Couldn't update: no connection. The last good copy is still in use.               |
      | the server answers 500                    | Couldn't update: GitHub answered 500. The last good copy is still in use.         |
      | the file is cut in half                   | The published catalog can't be read. The last good copy is still in use.          |
      | the file has 65537 bytes                  | The published catalog is too large. The last good copy is still in use.           |
      | the file is a valid catalog of revision 6 | The published catalog is older than this one. The last good copy is still in use. |
      | the file is a catalog of format 2         | The published catalog needs a newer Alondra. The last good copy is still in use.  |

  @id:first-start-without-network @unit
  Scenario: Alondra has a catalog before its first download
    Given an Alondra home with no saved catalog and no network
    When the daemon starts
    Then the catalog in use is the one that ships inside Alondra
    And a node can start as usual

  @id:newer-of-saved-and-shipped @unit
  Scenario Outline: The newer of the saved copy and the shipped one is used
    Given a saved catalog of revision <saved> and one inside Alondra of revision <shipped>
    When the daemon starts
    Then the catalog in use is the one of revision <used>

    Examples:
      | saved | shipped | used |
      | 9     | 7       | 9    |
      | 7     | 9       | 9    |

  @id:unreadable-saved-copy @unit
  Scenario: A saved copy that cannot be read is set aside
    Given a saved catalog cut in half
    When the daemon starts
    Then the catalog in use is the one that ships inside Alondra
    And the next check that succeeds saves a good copy again

  @id:later-fields-are-ignored @unit
  Scenario: A catalog with fields this Alondra does not know is still read
    Given a valid catalog of format 1 whose model "claude-nova-9" also has the field "colour"
    When it is read
    Then "claude-nova-9" keeps its name and its price

  @id:one-check-at-a-time @unit
  Scenario: Asking twice makes one check
    Given a check of the catalog under way that has not been answered
    When the user presses "Update now" twice and the 6 hours of the automatic check are over
    Then the server has received one request for the catalog
    And once it answers every one of them shows its result

  @id:cut-while-saving @unit
  Scenario: A daemon stopped while it saves keeps a whole catalog
    Given a saved catalog of revision 7
    When the daemon is stopped after it wrote half of revision 8 and starts again
    Then the catalog in use is the whole one of revision 7
    And the next check brings revision 8

  @id:switched-off @unit
  Scenario: With the switch off nothing is asked for on its own
    Given "Update automatically" is off and a saved catalog of revision 7
    When 48 hours pass
    Then the servers of the catalog and of the prices have received no request
    And the catalog in use is still the one of revision 7
    And pressing "Update now" makes one check

  @id:asks-without-personal-data @unit
  Scenario: The requests say nothing of the user
    Given a daemon with accounts, projects and tasks
    When it asks for the catalog and for the public prices
    Then each request is a GET with no body and no query, whose only headers of its own are "User-Agent" with "alondrad/" and the version, "Accept" and "If-None-Match"
