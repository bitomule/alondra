@spec:legacy.release-from-ci
@decision:ci-signs-and-the-mac-publishes
Feature: GitHub Actions prepares a release and the maintainer's Mac publishes it
  A release starts in GitHub Actions: a job of the workflow "Release", in the environment
  "release", builds what a release ships from a commit of main, signs it with the Developer ID
  identity, notarizes it and uploads the archives and their manifest to a draft release of the
  tap repository. Nothing becomes public there. The maintainer's Mac then downloads those exact
  bytes, checks them against the manifest, runs the end-to-end tests and the upgrade rehearsal on
  them, tags the source commit and publishes the draft and the formula. The Mac never signs or
  builds the archives it publishes from a draft. A dry run goes through every step without
  publishing anything and reports how long each step took.

  @id:ci-leaves-a-draft @all-tests
  Scenario: A release job in GitHub Actions leaves a draft with signed, notarized archives
    Given "GITHUB_ACTIONS" is "true", the checkout is a clean commit of origin/main whose Cargo version is "0.4.0", the spec ledger lists nothing for it, and the signing and notary secrets are set
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then the tap repository holds a draft release "alondra-v0.4.0" with the archive of every target and "manifest.json"
    And "manifest.json" names the source commit, the sha256 of every archive and "notarized": true
    And no tag is created and the formula "Formula/alondra.rb" of the tap is not written

  @id:ci-never-publishes @all-tests
  Scenario: The publisher refuses to run inside GitHub Actions
    Given "GITHUB_ACTIONS" is "true"
    When "deploy/brew/release.py publish 0.4.0" or "deploy/brew/release.sh 0.4.0" runs
    Then it exits 1 with "Releases must run locally, never inside GitHub Actions"
    And no request that turns a release public or writes the formula reaches GitHub

  @id:ci-needs-the-ledger @all-tests
  Scenario: The release job refuses a commit whose suites were not validated
    Given "GITHUB_ACTIONS" is "true" and "alondra-spec validate" lists the suite "legacy/all-tests" for the commit
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then it exits 1 with "The spec ledger does not validate this commit: legacy/all-tests" before building anything

  @id:ci-refuses-other-sources @all-tests
  Scenario Outline: The release job refuses a source that is not the reviewed version on main
    Given "GITHUB_ACTIONS" is "true" and <state>
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then it exits 1 with "<message>" and nothing is uploaded

    Examples:
      | state                                        | message                                                |
      | the Cargo version is "0.3.102"               | Bump Cargo version in a reviewed PR first              |
      | the commit is not on origin/main             | Release source must be a commit already on origin/main |
      | the tag "alondra-v0.4.0" exists              | Tag exists; release a new version                      |

  @id:same-draft-again @all-tests
  Scenario Outline: A release job run again for the same version reuses only identical bytes
    Given the tap already holds a release "alondra-v0.4.0" that is <existing>
    When "deploy/brew/ci-release.py 0.4.0" runs again
    Then <outcome>

    Examples:
      | existing                                   | outcome                                                                  |
      | a draft with the same archives             | it keeps the draft and its assets and exits 0                            |
      | a draft with an archive of other bytes     | it exits 1 with "Immutable asset differs" and changes nothing            |
      | published                                  | it exits 1 with "Published release is immutable; release a new version"  |

  @id:temporary-keychain @all-tests
  Scenario: The release job signs from a keychain that lives only for the job
    Given the secret "ALONDRA_SIGNING_P12" holds the Developer ID identity as base64 and "ALONDRA_SIGNING_P12_PASSWORD" its password
    When the release job signs
    Then it imports the identity into a keychain created under "RUNNER_TEMP" for that job
    And it signs only when the imported identity's SHA-1 is the approved "137E48D7AF54AAA3DFC56B9820DACC897C20AF15", else exits 1 with "The imported identity is not the approved Developer ID identity"
    And the keychain and the decoded files are deleted when the job ends, whether it passed or failed

  @id:notarize-with-api-key @all-tests
  Scenario: With an App Store Connect API key the binaries are notarized
    Given "ALONDRA_NOTARY_KEY", "ALONDRA_NOTARY_KEY_ID" and "ALONDRA_NOTARY_ISSUER" are set
    When a release prepares the archive of a target
    Then the signed binaries of that target go to "xcrun notarytool submit --wait" as one zip with that key
    And the archive is packaged only when notarytool reports the status "Accepted"
    And "manifest.json" records "notarized": true

  @id:notarization-rejected @all-tests
  Scenario: A rejected notarization stops the release
    Given notarytool reports the status "Invalid" with the submission id "00000000-0000-0000-0000-000000000001"
    When a release prepares the archive of a target
    Then it exits 1 with "Notarization was not accepted: Invalid (submission 00000000-0000-0000-0000-000000000001)"
    And no archive is uploaded or tagged

  @id:local-without-key-signs-only @all-tests
  Scenario: A local release without an API key signs and does not notarize
    Given "GITHUB_ACTIONS" is not "true" and "ALONDRA_NOTARY_KEY" is not set
    When "deploy/brew/release.sh 0.4.0 --prepare" runs
    Then it signs every binary as before and never runs notarytool
    And "manifest.json" records "notarized": false

  @id:ci-needs-the-key @all-tests
  Scenario: The release job refuses to run without the notary key
    Given "GITHUB_ACTIONS" is "true", it is not a dry run without secrets, and "ALONDRA_NOTARY_KEY" is not set
    When "deploy/brew/ci-release.py 0.4.0" runs
    Then it exits 1 with "A release in GitHub Actions needs ALONDRA_NOTARY_KEY, ALONDRA_NOTARY_KEY_ID and ALONDRA_NOTARY_ISSUER" before building anything

  @id:old-manifest-reads @all-tests
  Scenario: A manifest written before notarization existed still reads
    Given a prepared release whose "manifest.json" has no "notarized" field
    When "deploy/brew/release.sh 0.3.102 --retry-publish" reads it
    Then it treats the archives as not notarized and publishes them as before

  @id:mac-publishes-the-draft @all-tests
  Scenario: The Mac publishes the draft's bytes
    Given the tap holds a draft "alondra-v0.4.0" whose "manifest.json" names the commit the clean local checkout is at
    When "deploy/brew/release.sh 0.4.0 --from-draft" runs
    Then it downloads every archive of the draft and checks its sha256 against the manifest
    And it runs the end-to-end tests the release names and the upgrade rehearsal on those archives
    And it tags that commit "alondra-v0.4.0", publishes the draft and writes the formula with those sha256
    And it never runs codesign --sign, notarytool or a build of the shipped binaries

  @id:draft-mismatch-refused @all-tests
  Scenario Outline: The Mac refuses a draft that does not match
    Given the tap holds a draft "alondra-v0.4.0" where <mismatch>
    When "deploy/brew/release.sh 0.4.0 --from-draft" runs
    Then it exits 1 with "<message>", creates no tag and the draft stays a draft

    Examples:
      | mismatch                                              | message                                     |
      | an archive's sha256 differs from the manifest         | Draft archive differs from its manifest     |
      | the manifest names another commit than the checkout   | The draft was prepared from another commit  |
      | the manifest records "notarized": false               | The draft is not notarized                  |
      | the draft has no "manifest.json"                      | The draft has no manifest                   |

  @id:dry-run-without-secrets @all-tests
  Scenario: A dry run in a pull request signs ad hoc and publishes nothing
    Given "GITHUB_ACTIONS" is "true" and no signing or notary secret is set
    When "deploy/brew/ci-release.py 0.4.0 --dry-run" runs
    Then it builds, signs every binary with an ad hoc signature, packages and smoke-tests every archive
    And it runs no notarytool, makes no request to the tap and creates no tag
    And it writes "timings.json" with the seconds of the steps "checks", "build", "sign", "notarize", "package", "smoke" and "upload", a skipped step as null
    And it appends the same steps as a Markdown table to the file "GITHUB_STEP_SUMMARY" names

  @id:dry-run-with-secrets @all-tests
  Scenario: A dry run on main signs and notarizes for real and publishes nothing
    Given "GITHUB_ACTIONS" is "true" and the signing and notary secrets are set
    When "deploy/brew/ci-release.py 0.4.0 --dry-run" runs
    Then it signs with the Developer ID identity and notarizes as a release does
    And it makes no request to the tap and creates no tag
    And "timings.json" holds a number for every step but "upload"

  @id:workflow-shape @all-tests
  Scenario: The release workflow keeps its secrets in the release job
    Given ".github/workflows/release.yml"
    When a test reads it
    Then its triggers are "workflow_dispatch" with the inputs "version" and "dry_run", and "pull_request" to main for the release workflow and "deploy/brew/**"
    And the job that runs on "pull_request" names no environment, reads no secret and passes "--dry-run"
    And the job that reads "ALONDRA_SIGNING_P12", "ALONDRA_NOTARY_KEY" or "ALONDRA_TAP_TOKEN" names the environment "release" and runs only on "workflow_dispatch"
    And every job grants the token "contents: read" and nothing more
    And runs of the same version wait for each other instead of cancelling
