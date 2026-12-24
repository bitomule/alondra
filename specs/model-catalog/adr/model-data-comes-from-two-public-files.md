+++
title = "What Alondra knows of models comes from two public files, checked and kept on each Mac"
component = "model-catalog"
+++

## Context

A new model used to need a change of code, a release of Alondra and an update of every Mac, only to get its name and its price. Prices of the three providers change several times a year. A service of ours that served them would be one more thing to keep alive, and would see every Mac that asks.

## Decision

Two public files are read over HTTPS from GitHub. The first is "catalog/models.toml" in Alondra's repository: special names, corrected prices, the program version each model needs and the program versions known to fail. The second is LiteLLM's list of prices, of which only the models of the three providers are kept. Each is asked for with its ETag, checked before it is used, saved whole or not at all, and replaced only by a good one; a copy of both ships inside Alondra. The user can switch the automatic check off. A price is chosen in one order everywhere: the user's, the catalog's, LiteLLM's, the shipped one.

The user's prices and the switch live in "models.toml" in Alondra's home and not in "options.toml": an earlier Alondra refuses an "options.toml" with a key it does not know, so going back a version would lose the accounts and every other option.

The catalog has a format number, for changes an old Alondra could not read, and a revision, so an old copy served by a cache never replaces a newer one. Fields an Alondra does not know are ignored, because every released version keeps reading the same file.

## Consequences

A mistake in the catalog also reaches every Mac by itself. A test refuses to publish an invalid file, the daemon checks it again, it is only data, and the user's price always wins. A wrong but valid price is fixed by publishing a higher revision; the costs already estimated with it stay. GitHub sees the address of each Mac that asks, as it does with the search for releases.

## Confirmation

"model-catalog.catalog" and "model-catalog.prices".
