## How the rollback works
<!-- section: rollback.previous-version-overview explains: rollback.previous-version -->

`alondra rollback` is the way back when an update broke the service or the tasks. It reads the
installed version from the Homebrew links, picks the highest earlier release whose signed archive
the local release kept in the Alondra cache, and checks it before touching anything: the archive's
checksum against its manifest, the signature and team of every binary, the version it reports, and
that its daemon accepts this HOME. Only then does it move the install links, hold Homebrew's
updates so the daemon does not reinstall the broken version, and restart the service through the
older client's own service repair, which runs it under launchd. It finishes by checking that the
client and the service report the older version; if the service does not, it puts the install back.
It never edits stored data, and `alondra rollback --release` lets updates resume.
