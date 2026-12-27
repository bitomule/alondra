+++
title = "An update is recorded before its updater runs, and a restart reads the program instead of running it again"
component = "program-updates"
+++

## Context

The automatic update of Alondra records an attempt only when the updater has ended, so a restart in the middle runs it again. For the programs that would mean two updaters at once, or turns held for ever by an update nobody is making.

## Decision

One file in Alondra's home, "program-updates.json", holds for each program the newest version known and when this Mac first saw it, the update under way and how the last one ended, and the switch of the automatic mode. The update under way is written, whole or not at all, before anything starts, with its step (waiting or installing), the version it starts from and the updater's process.

The daemon is the only writer. Whether turns are held comes from that record alone. After a restart an update that waited goes on waiting; one that was installing is never launched again: Alondra waits for its process if it still lives, and otherwise asks the program its version and closes the update with what it answers.

The file is new, and not part of "options.toml", because an earlier Alondra refuses options it does not know.

## Consequences

A failed or interrupted update needs the user, or a later version, to be tried again. An earlier Alondra ignores the file. A file that cannot be read is set aside, holds nothing and turns the automatic mode off.

## Confirmation

"program-updates.installing/restart-in-the-middle", "program-updates.installing/pressed-twice" and "program-updates.installing/unreadable-record".
