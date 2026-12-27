@spec:ci.release-from-ci
@decision:ci-publishes-releases
Feature: GitHub Actions makes a whole release, and the maintainer only approves it
  A release happens in GitHub Actions: one job of the workflow "Release", in the environment
  "release", waits for the maintainer's approval and then does everything. It builds what a release
  ships from a commit of main, signs it with the Developer ID identity, notarizes it, runs the
  end-to-end tests and the upgrade rehearsal on those archives, uploads them to a draft release of
  the tap repository, tags the source commit, publishes the draft and writes the formula. Nothing
  leaves the job before the tests and the rehearsal passed. A job run again after a cut goes on with
  the bytes it had already uploaded and never makes others. The maintainer's Mac takes no part; a
  release made whole on it stays as a reserve for a day GitHub cannot. A dry run goes through every
  step without publishing anything and reports how long each step took. The dry run of a pull
  request and the warming of the remote cache are tried up to three times when GitHub gives them no
  machine, and an attempt that got none stays red. The release job is tried once.

  @id:ci-publishes-the-release @unit
  Scenario: A release job in GitHub Actions publishes signed, notarized and rehearsed archives
    Given "GITHUB_ACTIONS" is "true", the checkout is a clean commit of origin/main whose Cargo version is "0.4.0", the spec ledger lists nothing for it, the signing and notary secrets are set and the tap holds no release "alondra-v0.4.0"
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then it takes the steps "checks", "build", "sign", "notarize", "package", "smoke", "tests", "rehearsal", "upload", "tag" and "publish" in that order
    And the source repository holds the annotated tag "alondra-v0.4.0" on that commit
    And the tap repository holds the public release "alondra-v0.4.0" with the archive of every target and "manifest.json"
    And the formula "Formula/alondra.rb" of the tap names "0.4.0" and the sha256 of those archives
    And "manifest.json" names the source commit, the sha256 of every archive and "notarized": true

  @id:nothing-leaves-before-the-rehearsal @unit
  Scenario Outline: A release that fails its tests or its rehearsal leaves nothing behind
    Given "GITHUB_ACTIONS" is "true" and <failure>
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then it exits 1 and names <failure>
    And the only requests the tap and the source repository received are reads

    Examples:
      | failure                                                       |
      | the test "//crates/engine-sdk:engine_sdk_host_test" fails     |
      | the case "sdk-upgrade" of the upgrade rehearsal fails         |
      | the rehearsal's result lacks the case "fresh-sdk"             |
      | the rehearsal's result names an archive of another sha256     |

  @id:tests-hold-no-secret @unit
  Scenario: The tests and the rehearsal run without the job's secrets
    Given the signing, notary, tap and cache secrets and the token of the source repository are set
    When the release job runs its end-to-end tests and its upgrade rehearsal
    Then the environment of the tests holds none of them
    And the environment of the rehearsal holds, of them, only "GH_TOKEN", with which it downloads the previous release

  @id:only-the-release-job-publishes @unit
  Scenario Outline: The commands of the Mac refuse to run inside GitHub Actions
    Given "GITHUB_ACTIONS" is "true"
    When "<command>" runs
    Then it exits 1 with "Inside GitHub Actions only deploy/brew/ci-release.py releases"
    And no request reaches GitHub

    Examples:
      | command                              |
      | deploy/brew/release.py publish 0.4.0 |
      | deploy/brew/release.sh 0.4.0         |

  @id:ci-needs-the-ledger @unit
  Scenario: The release job refuses a commit whose suites were not validated
    Given "GITHUB_ACTIONS" is "true" and "alondra-spec validate" lists the suite "legacy/all-tests" for the commit
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then it exits 1 with "The spec ledger does not validate this commit: legacy/all-tests" before building anything

  @id:ci-brings-the-ledger @unit
  Scenario: The release job brings the validation ledger before it reads it
    Given "GITHUB_ACTIONS" is "true" and a checkout that holds only the release commit
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then before "alondra-spec validate" it fetches "refs/probata/ledger" of origin into "refs/probata/ledger" and "refs/probata/remotes/origin/ledger"
    And when that fetch fails it exits 1 with "The validation ledger of origin could not be read" before building anything

  @id:ci-refuses-other-sources @unit
  Scenario Outline: The release job refuses a source that is not the reviewed version on main
    Given "GITHUB_ACTIONS" is "true" and <state>
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then it exits 1 with "<message>" and nothing is uploaded

    Examples:
      | state                                             | message                                                |
      | the Cargo version is "0.3.102"                    | Bump Cargo version in a reviewed PR first              |
      | the commit is not on origin/main                  | Release source must be a commit already on origin/main |
      | the tag "alondra-v0.4.0" exists on another commit | Tag exists; release a new version                      |

  @id:run-again-goes-on @unit
  Scenario Outline: A release job run again goes on from where the one before was cut
    Given a release job of the same commit uploaded its archives and was cut with <left>
    When "deploy/brew/ci-release.py 0.4.0" runs again
    Then it downloads the archives of that release, checks each sha256 against its manifest and builds, signs and notarizes nothing
    And it runs the end-to-end tests and the upgrade rehearsal on those archives
    And it <rest>, and exits 0 with the published bytes equal to the uploaded ones

    Examples:
      | left                                          | rest                                                        |
      | a draft and no tag                            | tags the commit, publishes the draft and writes the formula |
      | a draft and the tag on the commit             | publishes the draft and writes the formula                  |
      | a public release and the formula of "0.3.104" | writes the formula                                          |

  @id:run-again-when-done @unit
  Scenario: A release job run again after the release is complete changes nothing
    Given the tap holds the public release "alondra-v0.4.0" of the same commit and the formula names "0.4.0" with its sha256
    When "deploy/brew/ci-release.py 0.4.0" runs again
    Then it exits 0 with "alondra-v0.4.0 is already published" before building anything, and every request it made is a read

  @id:uploaded-mismatch-refused @unit
  Scenario Outline: The release job refuses an uploaded release that does not match
    Given the tap holds a release "alondra-v0.4.0" where <mismatch>
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then it exits 1 with "<message>" before building anything, creates no tag and leaves that release as it was

    Examples:
      | mismatch                                            | message                                      |
      | an archive's sha256 differs from the manifest       | Uploaded archive differs from its manifest   |
      | the manifest names another commit than the checkout | The release was prepared from another commit |
      | the manifest records "notarized": false             | The uploaded release is not notarized        |
      | there is no "manifest.json"                         | The uploaded release has no manifest         |
      | the manifest names an archive the release lacks     | The uploaded release is incomplete           |

  @id:temporary-keychain @unit
  Scenario: The release job signs from a keychain that lives only for the job
    Given the secret "ALONDRA_SIGNING_P12" holds the Developer ID identity as base64 and "ALONDRA_SIGNING_P12_PASSWORD" its password
    When the release job signs
    Then it imports the identity into a keychain created under "RUNNER_TEMP" for that job
    And it signs only when the imported identity's SHA-1 is the approved "137E48D7AF54AAA3DFC56B9820DACC897C20AF15", else exits 1 with "The imported identity is not the approved Developer ID identity"
    And the keychain and the decoded files are deleted when the job ends, whether it passed or failed

  @id:notarize-with-api-key @unit
  Scenario: With an App Store Connect API key the binaries are notarized
    Given "ALONDRA_NOTARY_KEY", "ALONDRA_NOTARY_KEY_ID" and "ALONDRA_NOTARY_ISSUER" are set
    When a release prepares the archive of a target
    Then the signed binaries of that target go to "xcrun notarytool submit --wait" as one zip with that key
    And the archive is packaged only when notarytool reports the status "Accepted"
    And "manifest.json" records "notarized": true

  @id:notarization-rejected @unit
  Scenario: A rejected notarization stops the release
    Given notarytool reports the status "Invalid" with the submission id "00000000-0000-0000-0000-000000000001"
    When a release prepares the archive of a target
    Then it exits 1 with "Notarization was not accepted: Invalid (submission 00000000-0000-0000-0000-000000000001)"
    And no archive is uploaded or tagged

  @id:local-without-key-signs-only @unit
  Scenario: A local release without an API key signs and does not notarize
    Given "GITHUB_ACTIONS" is not "true" and "ALONDRA_NOTARY_KEY" is not set
    When "deploy/brew/release.sh 0.4.0 --prepare" runs
    Then it signs every binary as before and never runs notarytool
    And "manifest.json" records "notarized": false

  @id:ci-needs-the-key @unit
  Scenario: The release job refuses to run without the notary key
    Given "GITHUB_ACTIONS" is "true", it is not a dry run without secrets, and "ALONDRA_NOTARY_KEY" is not set
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then it exits 1 with "A release in GitHub Actions needs ALONDRA_NOTARY_KEY, ALONDRA_NOTARY_KEY_ID and ALONDRA_NOTARY_ISSUER" before building anything

  @id:build-reads-the-cache @unit
  Scenario Outline: The release job reads the remote cache and never writes to it
    Given "GITHUB_ACTIONS" is "true" and "BUILDBUDDY_API_KEY" is <key>
    When the release job calls Bazel
    Then <cache>
    And no argument of any program holds the key

    Examples:
      | key     | cache |
      | set     | the key is in a file under "RUNNER_TEMP" of mode 0600, removed when the job ends whether it passed or failed, and every call passes "--config=buildbuddy" after "--config=ci" and "--noremote_upload_local_results" last |
      | not set | every call passes "--config=ci" without "--config=buildbuddy", so it compiles from scratch |

  @id:old-manifest-reads @unit
  Scenario: A manifest written before notarization existed still reads
    Given a prepared release whose "manifest.json" has no "notarized" field
    When "deploy/brew/release.sh 0.3.102 --retry-publish" reads it
    Then it treats the archives as not notarized and publishes them as before

  @id:mac-is-the-reserve @unit
  Scenario: A release made whole on the Mac still works
    Given "GITHUB_ACTIONS" is not "true", a clean checkout of a commit of origin/main whose Cargo version is "0.4.0" and no release "alondra-v0.4.0"
    When "deploy/brew/release.sh 0.4.0" runs
    Then it builds, signs and rehearses the archives on that Mac, tags the commit, publishes the release and writes the formula
    And "--from-draft" is an unknown argument, refused with exit 2

  @id:rehearsal-needs-no-real-home @rehearsal
  Scenario: The upgrade rehearsal starts from invented data
    Given a machine with no "~/.alondra" whose system language is English
    When "deploy/brew/upgrade-rehearsal.py" runs without "--case" from the release "0.3.104"
    Then it runs the cases "empty-legacy-stores", "tableless-legacy-store", "outdated-launcher", "fresh-previous", "previous-doctor", "sdk-upgrade", "sdk-upgrade-delivered", "to-launchd" and "fresh-sdk", each on a home the previous or the new release wrote inside the rehearsal's folder
    And every daemon and command of a case gets the same "ALONDRA_LANG", the language its cards declare

  @rehearsal
  Scenario Outline: The upgrade rehearsal changes nothing outside its own folder
    Given a rehearsal running on a Mac with the worktree volume "AlondraWorktrees" mounted
    When a process of the rehearsal <acts>
    Then macOS refuses it with "Operation not permitted"

    Examples:
      | acts                                                                  |
      | writes a file under the user's home                                   |
      | writes a file in a folder outside both the home and the rehearsal's   |
      | runs "/usr/sbin/diskutil", which finds and mounts volumes             |
      | runs "/usr/bin/tmutil", which changes what Time Machine backs up      |
      | runs "/usr/bin/mdutil", which changes what Spotlight indexes          |

  @id:previous-doctor-reads-settled-settings @rehearsal
  Scenario: The previous doctor reads the settings once the new daemon has written all of them
    Given the case "previous-doctor" starts the new daemon on an "options.toml" that has only "projects_root"
    When the previous release's "alondra doctor" runs
    Then it runs only after the new daemon wrote its accounts to that file
    And the case fails only when that doctor changes what the new daemon wrote

  @id:live-case-on-request @rehearsal
  Scenario: The case on a copy of the real home runs only when it is named
    Given a Mac with a "~/.alondra"
    When "deploy/brew/upgrade-rehearsal.py" runs
    Then with "--case live" it rehearses the upgrade on a copy of that home and writes no result
    And without it nothing under "~/.alondra" is read, and a result without "live" is enough to publish

  @id:dry-run-without-secrets @unit
  Scenario: A dry run in a pull request signs ad hoc and publishes nothing
    Given "GITHUB_ACTIONS" is "true" and no signing or notary secret is set
    When "deploy/brew/ci-release.py 0.4.0 --dry-run" runs
    Then it builds, signs every binary with an ad hoc signature, packages, smoke-tests and rehearses every archive, and runs the end-to-end tests
    And it runs no notarytool, creates no tag and every request to the tap is a read of the previous release
    And it writes "timings.json" with the seconds of the steps "checks", "build", "sign", "notarize", "package", "smoke", "tests", "rehearsal", "upload", "tag" and "publish", a skipped step as null
    And it appends the same steps as a Markdown table to the file "GITHUB_STEP_SUMMARY" names

  @id:dry-run-with-secrets @unit
  Scenario: A dry run on main signs and notarizes for real and publishes nothing
    Given "GITHUB_ACTIONS" is "true" and the signing and notary secrets are set
    When "deploy/brew/ci-release.py 0.4.0 --dry-run" runs
    Then it signs with the Developer ID identity, notarizes, tests and rehearses as a release does
    And it creates no tag and every request to the tap is a read of the previous release
    And "timings.json" holds a number for every step but "upload", "tag" and "publish"

  @id:workflow-shape @unit
  Scenario: The release workflow keeps its secrets and its write permission in the release job
    Given ".github/workflows/release.yml"
    When a test reads it
    Then its triggers are "workflow_dispatch" with the inputs "version" and "dry_run", and "pull_request" to main for the release workflow and "deploy/brew/**"
    And every job that runs on "pull_request" names no environment, reads no secret, passes "--dry-run" and grants the token "contents: read" and nothing more
    And exactly one job reads a secret: it names the environment "release", runs only on "workflow_dispatch" of main, is tried once and grants the token "contents: write" and nothing more
    And every job checks out one commit, with "fetch-depth" 1 and "persist-credentials" false
    And runs of the same version wait for each other instead of cancelling

  @id:no-machine-tries-again @unit
  Scenario Outline: A job that got no machine is tried again, at most three times
    Given the job "<job>" of "<workflow>"
    When a test reads the workflow
    Then it has three attempts, equal in machine, permissions, environment, time limit, variables and steps
    And the first step of each attempt sets the output "started" of that attempt to "true"
    And the second and the third attempt run only when the run was not cancelled, the attempt before was not skipped and its "started" is not "true"

    Examples:
      | workflow                                | job     |
      | .github/workflows/release.yml           | dry-run |
      | .github/workflows/warm-remote-cache.yml | warm    |
