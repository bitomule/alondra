# Releasing

A release is prepared in GitHub Actions and published from the maintainer's Mac
([the decision](decisions/ci-signs-and-the-mac-publishes.md), [how it reads](reference/ci.md)).
The tag, the public release and the formula never come out of Actions: `release.py publish` and
`release.sh` refuse to run there.

## The flow
<!-- implements: ci/changed-files -->

1. A pull request bumps `Cargo.toml` and `version.bzl` and records the spec ledger for its tree.
2. The maintainer dispatches the workflow **Release** on `main` with the version. The job runs in the
   `release` environment, which waits for the maintainer's approval.
3. `deploy/brew/ci-release.py` refuses the run unless the Cargo version is the one asked for, the commit
   is on `origin/main`, the tag does not exist and `alondra-spec validate` lists nothing for the commit:
   no result missing and no file changed since the previous release without a spec.
   It does not run the suites again: the ledger is the evidence.
4. It builds what a release ships, signs it from a keychain created under `RUNNER_TEMP` for the job
   (deleted when the job ends, passed or failed), sends the signed binaries to Apple's notary service
   with an App Store Connect API key and uploads the archives and `manifest.json` to the draft release
   `alondra-v<version>` of the tap. Running it again keeps a draft with the same bytes and refuses any
   other.
5. On the Mac, `deploy/brew/release.sh <version> --from-draft` downloads the draft, checks every sha256
   against the manifest and the commit of the clean checkout, requires `"notarized": true`, runs the
   end-to-end tests and the upgrade rehearsal on those archives, tags the commit and publishes the draft
   and the formula. It never builds or signs.

A release prepared only on the Mac (`release.sh <version>`) still works. It notarizes when
`ALONDRA_NOTARY_KEY`, `ALONDRA_NOTARY_KEY_ID` and `ALONDRA_NOTARY_ISSUER` are set in the environment and
otherwise signs only, with `"notarized": false` in the manifest.

## Dry run

`ci-release.py <version> --dry-run` goes through every step but the upload and never tags. It writes
`timings.json` (seconds of `checks`, `build`, `sign`, `notarize`, `package`, `smoke` and `upload`; a
step that did not run is `null`) and appends the same table to the job summary.

- A pull request that changes `.github/workflows/release.yml` or `deploy/brew/**` runs it in a job
  with no environment and no secret: ad hoc signature, no notarization. It skips the checks that need
  the release to be on `main` (ancestry, tag) because a pull request is neither.
- The dispatch with `dry_run` runs it in the `release` environment with the real identity and the
  notary service.

## Secrets

All of them belong to the `release` environment, never to the repository.

| Secret | Holds |
| --- | --- |
| `ALONDRA_SIGNING_P12` | The Developer ID Application identity exported as `.p12`, base64 on one line |
| `ALONDRA_SIGNING_P12_PASSWORD` | The password of that `.p12` |
| `ALONDRA_NOTARY_KEY` | The App Store Connect API key (`.p8`), the text of the file |
| `ALONDRA_NOTARY_KEY_ID` | Its key id |
| `ALONDRA_NOTARY_ISSUER` | The issuer id of the team |
| `ALONDRA_TAP_TOKEN` | A fine-grained token with Contents read and write on `bitomule/homebrew-tap` only |

The job signs only when the imported identity's SHA-1 is the approved one fixed in
`deploy/brew/local-release.py`.

### Rotating

Replace the secret in the `release` environment (Settings, Environments, release). For the identity,
export the new `.p12`, set both signing secrets, and change the approved SHA-1 in
`local-release.py` in a reviewed pull request first. For the tap token, create the new token, replace
`ALONDRA_TAP_TOKEN`, then revoke the old one. Run a dispatch with `dry_run` on to check the notary key
and the identity before the next release.
