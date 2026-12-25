# TestFlight betas of the Apple apps

How the iPhone and Mac apps reach TestFlight. The specs under `specs/apple-beta/` are the source of
truth; where this page disagrees with one, the spec wins.

## The build number
<!-- section: apple-beta.build-number-overview explains: apple-beta.build-number -->

Both apps take their version and build number from `tools/shared.bzl` and share one App Store Connect
record. A number that is not above every uploaded build is refused before anything is built, because
TestFlight would never offer that build. `make increment-version` raises the number in a commit of its
own with its tag.

## The build that is uploaded
<!-- section: apple-beta.signed-build-overview explains: apple-beta.signed-build -->

`make build-release` builds both apps from a committed checkout with their App Store profiles, checks
the result and leaves the checked copy ready to upload. It uploads nothing.

## The beta of each release
<!-- section: apple-beta.with-each-release-overview explains: apple-beta.with-each-release, decision:a-mac-release-brings-its-beta -->

A release made on the maintainer's Mac ends with a beta when the apps changed since the last one. The
last beta is the newest build that iPhone and Mac both have in every TestFlight group, so one that
stopped halfway does not count. Something changed when a file the apps compile or carry, the demo's
sample cards included, or the list of their dependencies differs from the commit of that beta.

The release is already public when the beta starts. If the beta fails, the release ends with exit 3,
says what failed and shows a notification on the Mac. `make beta` tries again, and so does the next
release. `make beta-status` says whether a beta is due and which changes it would bring, and is the
way to know what to write in the notes given with `--beta-notes`.
