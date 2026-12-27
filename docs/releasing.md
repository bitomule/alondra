<!-- implements: ci/release-from-ci -->
# Releasing

GitHub Actions makes a whole release, and the maintainer only approves it
([the decision](../specs/ci/adr/ci-publishes-releases.md), [how it reads](reference/ci.md)).

## The flow
<!-- implements: ci/changed-files -->

1. A pull request bumps `Cargo.toml` and `version.bzl` and merges validated.
2. The maintainer dispatches the workflow **Release** on `main` with the version and `dry_run` off. The
   job runs in the `release` environment, which waits for the maintainer's approval.
3. `deploy/brew/ci-release.py` does the rest, in this order:

| Step | What it does |
| --- | --- |
| `checks` | Refuses the run unless the Cargo version is the one asked for, the commit is on `origin/main`, the tag names no other commit and `alondra-spec validate` lists nothing: no result missing and no file changed since the previous release without a spec. It fetches the ledger (`refs/probata/ledger`) and the history of the commit first and stops when it cannot. It reruns no suite: the ledger is the evidence |
| `build` | Builds what a release ships. With `BUILDBUDDY_API_KEY` it reads the remote cache, up to 48 downloads at once and still two compilations, and never writes to it, and every build and test is reported to BuildBuddy; without the key it compiles from scratch and reports nothing |
| `sign`, `notarize`, `package`, `smoke` | Signs from a keychain created under `RUNNER_TEMP` for the job (deleted when the job ends, passed or failed), sends the signed binaries to Apple's notary service with an App Store Connect API key, and packages and starts them |
| `tests` | The end-to-end tests of `RELEASE_ONLY_TESTS` (`local-release.py`), without any secret |
| `rehearsal` | The upgrade rehearsal on the packaged archive, with only the token it downloads the previous release with |
| `upload` | Leaves the archives and `manifest.json` in the draft release `alondra-v<version>` of the tap |
| `tag` | Creates the annotated tag on the source commit with the job's own token |
| `publish` | Makes the release public and writes the Homebrew formula |

A failure before `upload` leaves nothing outside the job.

## When a release is cut

Open the run that was cut and use **Re-run jobs**: it runs on the same commit, while a new dispatch would take
whatever `main` is at by then. With the archives already uploaded, the job downloads them, checks them
against their manifest and the commit, tests and rehearses them, and does what was left. It never builds
other bytes for the same version, and it changes nothing once the release is complete.

It refuses an uploaded release that does not match. `The uploaded release has no manifest` means the job was cut
in the middle of `upload`: nothing is public, so delete that draft in the tap by hand and run it again.

If only the `tag` step fails, the draft stays and nothing is public. Create the tag on the release's commit
from the Mac and use **Re-run jobs**:

```sh
git tag -a alondra-v<version> <commit> -m 'Alondra <version>'
git push origin refs/tags/alondra-v<version>
```

## The upgrade rehearsal

`deploy/brew/upgrade-rehearsal.py` updates the previous release to the new one on homes the two write inside
the rehearsal's own folder, in a fixed language. `make upgrade-rehearsal` runs it on this checkout's
build, and `FROM=<version>` picks the release to upgrade from. None of that reads `~/.alondra`.

`--case live` rehearses on a copy of the real `~/.alondra`. It runs only by hand and writes no result, so no
release waits for it: use it to look for a fault that only real data shows. `python3
deploy/brew/upgrade-rehearsal.py --help` has the command.

## From the Mac, in reserve

`deploy/brew/release.sh <version>` makes a whole release on the maintainer's Mac, for a day GitHub cannot. It
refuses to run inside GitHub Actions. It notarizes when `ALONDRA_NOTARY_KEY`, `ALONDRA_NOTARY_KEY_ID` and
`ALONDRA_NOTARY_ISSUER` are set in the environment and otherwise signs only, with `"notarized": false` in
the manifest. `--retry-publish` publishes the archives already prepared, without building them again.

### The TestFlight beta that goes with it
<!-- implements: apple-beta/with-each-release -->

Once the release is public and the formula names it, `release.sh` publishes a TestFlight beta of the iPhone and
Mac apps if they changed since the last one ([how it decides](reference/apple-beta.md)). A release GitHub
makes has no beta: run `make beta` on the Mac afterwards.

1. `make beta-status` says whether a beta is due and which changes it would bring. It changes nothing.
2. Write what testers should try in a file outside the checkout, with the sections `[en-US]`, `[de-DE]` and
   `[es-MX]` ([format](../deploy/apple/README.md#release-notes)), and pass it: `release.sh <version> --beta-notes <file>`.
   Without it the beta carries the English titles of the changes that touched the apps.

| Exit | Meaning |
| --- | --- |
| 0 | The release is complete, and so is its beta when one was due |
| 1 | The release stopped |
| 3 | The release is complete and its beta is not. The last line says why, and the Mac shows a notification |

After an exit 3, never release again for the beta. Fix the reason and run `make beta` (`NOTES=<file>` for the
notes), or leave it: the next release tries again. An agent that made the release tells the maintainer with a card.

## Dry run

`ci-release.py <version> --dry-run` goes through every step but `upload`, `tag` and `publish`. It writes
`timings.json` (the seconds of each step; a step that did not run is `null`) and appends the same table to
the job summary.

- A pull request that changes `.github/workflows/release.yml` or `deploy/brew/**` runs it in a job with no
  environment and no secret: ad hoc signature, no notarization, no cache. It skips the checks that need the
  release to be on `main` (ancestry, tag) because a pull request is neither, and it names what the ledger
  still lacks without stopping, because the change is usually still being validated.
- The dispatch with `dry_run` runs it in the `release` environment with the real identity, the notary
  service and the cache.

## When GitHub has no machine

GitHub sometimes finds no `xcode-27` machine and gives the job up after about 15 minutes. The dry run of
a pull request and `warm-remote-cache.yml` are then tried again by themselves, up to three attempts in the
same run. The job that makes the release is tried once: run it again by hand.

- Each attempt marks its output `started` in its first step. The next one runs only when that mark is
  missing, so a failure of an attempt that got a machine is not repeated.
- An attempt that got no machine stays red, and so does the whole run, even when a later one passes.
- A machine lost in the middle of a job may not report the mark, and the job is then tried again. Neither
  job publishes anything.
- A newer push still cancels the warming before it, with no further attempts.

## Secrets

All of these belong to the `release` environment, never to the repository.

| Secret | Holds |
| --- | --- |
| `ALONDRA_SIGNING_P12` | The Developer ID Application identity exported as `.p12`, base64 on one line |
| `ALONDRA_SIGNING_P12_PASSWORD` | The password of that `.p12` |
| `ALONDRA_NOTARY_KEY` | The App Store Connect API key (`.p8`), the text of the file |
| `ALONDRA_NOTARY_KEY_ID` | Its key id |
| `ALONDRA_NOTARY_ISSUER` | The issuer id of the team |
| `ALONDRA_TAP_TOKEN` | A fine-grained token with Contents read and write on `bitomule/homebrew-tap` only |
| `BUILDBUDDY_API_KEY` | Optional: a read-only key of the remote cache. Without it the job compiles from scratch |

The tag is created with the job's own `github.token`, which has `contents: write` only in that job.
`ci-release.py` takes the secrets out of its environment as it starts, so no program it runs inherits one it
was not given. Only the `security` commands take a password as an argument, so a failed one reports its name
and exit code and never its arguments. The job signs only when the imported identity's SHA-1 is the approved
one fixed in `deploy/brew/local-release.py`; a `.p12` exported without its private key stops the job by name.

Two more environments hold a `BUILDBUDDY_API_KEY` of their own: `cache-warm`, the key that writes to the
remote cache, which only `main` reaches, and `pull-request`, a read-only key for the check of the pull
requests of this repository. Each is a different key, so deleting one in BuildBuddy leaves the others.

### Rotating

Replace the secret in the `release` environment (Settings, Environments, release). For the identity,
export the new `.p12`, set both signing secrets, and change the approved SHA-1 in
`local-release.py` in a reviewed pull request first. For the tap token, create the new token, replace
`ALONDRA_TAP_TOKEN`, then revoke the old one. Run a dispatch with `dry_run` on to check the notary key
and the identity before the next release.
