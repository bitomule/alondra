<!-- implements: rollback -->
# Going back to the previous version

Use `alondra rollback` when an update broke the service or the tasks and you cannot trust
`alondra update` to fix it: the command needs no daemon, no task and no network.

## What it does

1. Reads the installed version from Homebrew's `opt/alondra` link.
2. Picks the highest earlier version whose release was prepared on this Mac
   (`~/Library/Caches/Alondra/releases/<version>`); `--to <version>` picks another one.
3. Checks the archive against its manifest, every binary's signature and Developer ID team, the
   versions the binaries report and that the daemon accepts this HOME. Nothing is changed before
   all of it passes.
4. Installs it in Homebrew's Cellar, repoints the `opt` and `bin` links and pins Alondra in Homebrew,
   so neither the daemon nor `alondra update` installs a newer release again.
5. Restarts the service under launchd with that release's own repair
   (`alondra doctor --fix --only service`) and waits until the client and the service report the
   older version. If the service does not, the previous install is restored and the command fails.

It never edits stored data.

## Resuming updates

`alondra rollback --release` removes the pin. Then `alondra update` installs the newest release.
