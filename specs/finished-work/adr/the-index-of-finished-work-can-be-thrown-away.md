+++
title = "The index of finished work is a separate file that can be thrown away"
component = "finished-work"
+++

## Context

Searching the text of every ended task needs an index: a real history has about 2,500 ended tasks
and 15,600 cards. A trial with SQLite's full text search, which Alondra already ships, indexed that
many cards in 1.3 seconds, took 47 MB on disk and answered each search in under a millisecond. In
the domain database those megabytes would travel with every backup and check of it, and writing them
with each command would slow down work that nobody searches. The daemon also keeps ended tasks out of
memory on purpose.

## Decision

The index is a SQLite file of its own in Alondra's home, made only from what the domain database
holds. A search first brings it up to date with what changed since the last one, and then answers. No
timer and no command writes it. A file that is missing, damaged, of another version or made from
other data is made again from nothing. Each search opens the file and closes it. No model and no
service outside the Mac takes part.

## Consequences

The first search after the file is lost takes a second or two more. Deleting the file is always
safe. The index finds words, not meanings, so work written in another language is not found. What
must outlive the file, such as how often the search is used, is kept in the domain database.

## Confirmation

The rules of `finished-work/index`.
