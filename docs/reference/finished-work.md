# The search of finished work

How the orchestrator and the agents find what was already done or decided. The specs under
`specs/finished-work/` are the source of truth; where this page disagrees with one, the spec wins.

## What is searched
<!-- section: finished-work.search-overview explains: finished-work.search -->

`search_finished_work` looks for words in closed requests, in done and cancelled tasks, in their
deliveries and in the decisions made on their cards: answered questions and the changes the user
asked for on a delivery. It does not search command permissions, notices, unanswered questions, the
cards Alondra opens itself, project code, conversations or attachments. A reopened task leaves the
results until it ends again.

Case and accents make no difference, a word also finds the words that start with it, and every word
has to be in the same entry. Entries with the words in their title come first, then the newest. A
page has 10 results unless another number is asked, 20 at most, and `next` asks for the following
one. Each result carries a fragment, its task and request, its date, how the work ended, its pull
requests and, for a decision, who answered.

## Reading one result
<!-- section: finished-work.reading-overview explains: finished-work.reading -->

`read_finished_work` opens a result by its `reference`: the whole delivery with its plan and the
changes asked, the question with its options and its answer, or what a task or request holds. A
long text comes in pages of at most 12,000 bytes that join into the whole. Reading marks nothing as
read and changes nothing.

An answer another program gives in the user's name is stored as the user's, and shown as such.

## Who finds what
<!-- section: finished-work.access-overview explains: finished-work.access, decision:an-agent-searches-only-its-project -->

The orchestrator searches every project, or one it names. An agent searches only the project of its
task, which Alondra takes from its credential and never from an argument. To an agent, work of
another project looks the same as work that does not exist.

## The index
<!-- section: finished-work.index-overview explains: finished-work.index, decision:the-index-of-finished-work-can-be-thrown-away -->

The index is a file of its own, `finished-work-index.sqlite`, beside the domain database. Each
search first brings it up to date with what changed since the last one; nothing updates it between
searches and nothing of it stays in memory. It can be deleted at any time: the next search makes it
again, as it does when the file is damaged or was made by another version or from other data.

## How much it is used
<!-- section: finished-work.usage-overview explains: finished-work.usage -->

`alondra metrics search [--period 7d|30d|90d|all] [--json]` says how many searches the orchestrator
and the agents ran, how many had results and how many results they opened. Alondra keeps only those
counts by day, never the words searched.
