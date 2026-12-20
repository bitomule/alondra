+++
id = "ci-signs-and-the-mac-publishes"
title = "GitHub Actions signs and notarizes into a draft; the maintainer's Mac publishes it"
status = "accepted"
date = "2026-12-20"
supersedes = []
superseded_by = ""
+++

## Context

Releases ran only on the maintainer's Mac: it ran the tests, built, signed with the Developer ID identity of its keychain, rehearsed the upgrade on copies of its own HOME and published. That holds the Mac for hours and leaves the signing key on one machine. GitHub Actions can build and sign on a macOS runner, but the upgrade rehearsal needs a real installation to replace, and a runner cannot reach the Mac's HOME, its launchd job or its Homebrew install. The archives and the formula live in the tap repository, which the workflow's own token cannot write to.

## Decision

A job of the workflow `Release`, in the `release` environment, builds what ships from a commit of `main`, signs it from a keychain that lives only for the job, notarizes it with an App Store Connect API key and uploads the archives and `manifest.json` to a draft release of the tap, with a fine-grained token that can write only the tap's contents. It refuses a commit the spec ledger does not validate instead of running the suites again on the runner. It never tags, never turns a release public and never writes the formula. The maintainer's Mac runs `release.sh <version> --from-draft`: it downloads the draft's bytes, checks them against the manifest, runs the end-to-end tests and the upgrade rehearsal on them, tags the source commit and publishes. A local release without a draft still works as before and notarizes when the API key is present. `--dry-run` goes through every step but the upload, with an ad hoc signature when there are no secrets, and reports the seconds of each step.

## Consequences

The signing identity, the notary key and the tap token live as secrets of the `release` environment, which waits for the maintainer's approval on every run. Published bytes are always the bytes CI signed: the Mac verifies, it never rebuilds. The end-to-end tests and the rehearsal stay on the Mac, because the runner cannot run them. Notarization is new: CLI archives cannot be stapled, so Gatekeeper checks the ticket online. Rotating a secret means replacing it in the environment; `docs/releasing.md` says how.

## Confirmation

The tests of `legacy.release-from-ci` drive `ci-release.py` and `release.sh --from-draft` with doubles of `gh`, `codesign`, `security` and `notarytool`, and a test reads `.github/workflows/release.yml`. A dry run on the pull request and another on `main` report their step times.
