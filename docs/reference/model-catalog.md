# Models, prices and estimated costs

What Alondra knows of each model, where it comes from and how it becomes the cost of a task.

## The catalog
<!-- section: model-catalog.catalog-overview explains: model-catalog.catalog, decision:model-data-comes-from-two-public-files -->

When a new model comes out its name and price reach your Mac without updating Alondra. They are in a
small file of the public repository that your Mac reads from GitHub every 6 hours. If it has not
changed GitHub sends nothing. Before using a new copy Alondra checks it, and a file that is broken,
too large or older than yours changes nothing: you keep the last good one. With no network you keep
it too, and the first one comes inside Alondra. The file is only data. It cannot run anything or
choose the model of a task.

## Which price is used
<!-- section: model-catalog.prices-overview explains: model-catalog.prices -->

The first that exists: yours, the one Alondra corrects, LiteLLM's public list and the one inside
Alondra. Each exact version has its own price. A version nobody has priced shows its tokens and "no
price", never 0. Your own prices go in `~/.alondra/models.toml`, in dollars per million tokens:

```toml
[prices."codex/gpt-6.1-sol"]
input = 2.0
output = 10.0
cache_read = 0.10
cache_write = 2.50
```

The two cache prices are optional; without them those tokens cost as input. A mistake in the file is
said in Settings, and the next price of the order is used.

## Estimated costs
<!-- section: model-catalog.estimated-cost-overview explains: model-catalog.estimated-cost, decision:an-estimated-cost-is-fixed-once -->

Claude Code says what its work costs and Alondra keeps that figure, even if you write a price of
your own. Codex and Antigravity only say their tokens, so Alondra estimates the cost and marks it as
estimated. It is worked out once, when the task ends, and does not move if the price changes later.
If the model had no price yet, it is worked out when the first one appears, while the task is less
than 90 days old. Codex tasks that ended before this existed get their estimate too. Antigravity ones
do not, because their tokens were not kept. It is the base price, not your bill.

## Tokens of an Antigravity task
<!-- section: antigravity-turns.token-spend-overview explains: antigravity-turns.token-spend -->

At the end of each turn Antigravity says how many tokens it used, and Alondra adds them to the task
under the model of that turn. If a turn says nothing usable, the task goes on and nothing is added.

## Estimated costs in the metrics
<!-- section: metrics-report.estimated-costs-overview explains: metrics-report.estimated-costs -->

Totals and averages count given and estimated costs together, and a line says how much is estimated.
The row of a model with any estimated cost says so. Tasks with no price stay out of the averages.

## Models and prices in Settings
<!-- section: settings-screen.models-and-prices-overview explains: settings-screen.models-and-prices -->

The screen has the switch of the automatic update, "Update now", the last changes and the price of
each model you can use or have used, with where it comes from. Each Mac has its own. With the switch
off Alondra asks for nothing on its own and keeps using the copy it has; "Update now" still works.

## Programs that are too old for a model
<!-- section: model-catalog.program-versions-overview explains: model-catalog.program-versions -->

When Claude Code, Codex or Antigravity changes version, Alondra reads again which models it offers.
If the installed version is too old for a model of the catalog, `alondra doctor` warns you with the
models you are missing and the version they need. It is a warning: what you have keeps working.
