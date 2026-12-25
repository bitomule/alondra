@spec:apple-beta.with-each-release
@decision:a-mac-release-brings-its-beta
Feature: A release made on the Mac also publishes the beta of the apps when they changed
  A release of Alondra made on the maintainer's Mac ends by publishing a TestFlight beta of the iPhone
  and Mac apps when something they compile or carry changed since the last beta. The beta comes after
  the release is complete, so no fault of the beta can stop or undo a release. App Store Connect says
  which beta was the last: the newest build that both platforms have in every group, so one that
  stopped halfway never counts, and the tag of its build number says which commit it was made from.
  When the beta fails, the release says so with an exit code of its own and a notice on the Mac, and
  the next release tries again.

  @id:last-beta @unit
  Scenario Outline: The last beta is the newest one both platforms have in every group
    Given App Store Connect holds the build 71 of "0.3.0" for iPhone and Mac in both groups of "BETA_GROUP", and <newer>
    When the last beta is looked up
    Then it is the build <last>

    Examples:
      | newer                                                       | last |
      | the build 72 for iPhone and Mac in both groups              | 72   |
      | the build 72 only for iPhone                                | 71   |
      | the build 72 for both, with the Mac one in no group         | 71   |
      | the build 72 for both, with the iPhone one in a single group | 71   |
      | the build 72 for both, with the Mac one marked "INVALID"    | 71   |

  @id:what-counts-as-a-change @unit
  Scenario Outline: A beta is due when something the apps compile or carry changed
    Given the last beta was made from the commit of the tag "v0.3.0-71", and since then main changed only <change>
    When it is decided whether a beta is due
    Then the answer is <due>

    Examples:
      | change                                                          | due |
      | a Swift file the iPhone app compiles                            | yes |
      | a Swift file only the Mac app compiles                          | yes |
      | a sample card of the demo mode, outside "apple/"                | yes |
      | a Swift file the apps compiled, now deleted                     | yes |
      | the BUILD file of a package whose sources the apps compile      | yes |
      | a ".bzl" file those packages load, such as "tools/shared.bzl"   | yes |
      | "Package.resolved", "Package.swift" or "MODULE.bazel"           | yes |
      | a test under "apple/"                                           | no  |
      | a Rust file under "crates/" with "Cargo.toml" and "version.bzl" | no  |
      | nothing                                                         | no  |

  @id:unknown-origin-is-due @unit
  Scenario: A last beta whose commit is unknown makes a beta due
    Given the last beta is the build 71 and origin has no tag "v0.3.0-71"
    When it is decided whether a beta is due
    Then a beta is due, and the reason names the missing tag

  @id:published-after-the-release @unit
  Scenario: The beta goes out once the release is complete
    Given a beta is due
    When "deploy/brew/release.sh 0.4.0" runs
    Then the beta starts only after the release "alondra-v0.4.0" is public and the formula names "0.4.0"
    And the iPhone and Mac builds go to the groups "Internal Pilot" and "Private Pilot"
    And it exits 0 and names the version and build of the beta

  @id:nothing-changed @unit
  Scenario: Without changes in the apps the release ends without a beta
    Given no beta is due and the last one is the build 71 of "0.3.0"
    When "deploy/brew/release.sh 0.4.0" runs
    Then it exits 0 with "The apps have not changed since beta 0.3.0 (71)"
    And main gets no commit, nothing is built for TestFlight and every request to App Store Connect is a read

  @id:only-a-complete-release @unit
  Scenario: A release that did not finish publishes no beta
    Given a beta is due
    When "deploy/brew/release.sh 0.4.0 --prepare" runs, or a release fails before its formula is written
    Then nothing asks for or publishes a beta

  @id:number-above-apple @unit
  Scenario: The build number goes above App Store Connect and reaches main before the upload
    Given "tools/shared.bzl" on main holds the build 69 and App Store Connect already holds the build 70
    When a beta is published
    Then its build number is 71
    And main holds "🔖 Release 0.3.0 (71)", and origin the tag "v0.3.0-71" on that commit, before the first upload starts
    And origin gets no other tag

  @id:main-moves-meanwhile @unit
  Scenario: A merge that lands meanwhile does not stop the beta
    Given another commit reaches main between reading it and pushing the new build number
    When a beta is published
    Then the number is raised again on the new main and the beta is built from there
    And after three failed pushes it stops before building anything

  @id:notes-from-the-releaser @unit
  Scenario: The notes are the ones given with the release
    Given a file with the sections "[en-US]", "[de-DE]" and "[es-MX]"
    When "deploy/brew/release.sh 0.4.0 --beta-notes <file>" publishes a beta
    Then the beta carries those notes in the three languages
    And a file that does not exist or has no section with text stops the release with exit 1 before it builds anything

  @id:notes-from-titles @unit
  Scenario: Without notes the beta carries the titles of the changes that touched the apps
    Given no notes were given, and since the last beta one commit changed the apps and another only the daemon
    When a beta is published
    Then its "en-US" notes hold the title of the first commit and not the second

  @id:failed-beta-keeps-the-release @unit
  Scenario Outline: A beta that fails leaves the release complete and says so
    Given a beta is due and <failure>
    When "deploy/brew/release.sh 0.4.0" runs
    Then the release "alondra-v0.4.0" is public and the formula names "0.4.0"
    And it exits 3, and its last line is "Alondra 0.4.0 is published, but its TestFlight beta is not: <reason>. Retry with: make beta"
    And the Mac shows a notification with that reason

    Examples:
      | failure                                                   | reason                                          |
      | App Store Connect does not answer                         | App Store Connect could not be read             |
      | the TestFlight build fails                                | the build failed                                |
      | the iPhone upload fails                                   | the iPhone app was not uploaded                 |
      | the Mac app is uploaded and does not reach its groups     | the Mac app did not reach its groups            |
      | the notes in "de-DE" cannot be written                    | the notes in de-DE are missing                  |

  @id:failed-beta-is-tried-again @unit
  Scenario: The next release publishes the beta the previous one could not
    Given the build 72 reached only iPhone, and nothing changed in the apps since
    When the next release ends, or "make beta" runs
    Then a beta is due and goes out with the build 73 for iPhone and Mac

  @id:one-beta-at-a-time @unit
  Scenario: Two betas never run at once on the Mac
    Given a beta is being published on this Mac
    When "make beta" runs
    Then it exits 1 with "Another beta is being published on this Mac" before raising any number

  @id:status-only-reads @unit
  Scenario: Asking whether a beta is due changes nothing
    When "make beta-status" runs
    Then it prints the last beta, whether one is due and the titles of the changes that touched the apps
    And nothing is built, pushed or uploaded
