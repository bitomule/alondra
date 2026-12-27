-- implements: sdd-record
-- Created on every open. The record of an ended task, which no pruning touches: it is written
-- when the task ends, rewritten when it ends again, and read by `alondra metrics specs`. A figure
-- Alondra did not have stays NULL.
CREATE TABLE IF NOT EXISTS sdd_records (
 task_id TEXT PRIMARY KEY CHECK(length(task_id)>0),
 outcome TEXT NOT NULL CHECK(outcome IN('done','cancelled')),
 specs TEXT NOT NULL CHECK(specs IN('no_specs','none','light','full')),
 staged INTEGER NOT NULL CHECK(staged IN(0,1)),
 created_at INTEGER NOT NULL,
 first_delivery_at INTEGER,
 done_at INTEGER NOT NULL,
 validation_rounds INTEGER NOT NULL,
 unmet_before_delivery INTEGER NOT NULL,
 amendments_requested INTEGER NOT NULL,
 amendments_approved INTEGER NOT NULL,
 delivery_rejections INTEGER NOT NULL,
 reviewer_changes INTEGER NOT NULL,
 reopened INTEGER NOT NULL,
 fixes INTEGER NOT NULL DEFAULT 0,
 cost_micros INTEGER,
 cost_by_model TEXT NOT NULL CHECK(json_valid(cost_by_model)),
 stages TEXT NOT NULL CHECK(json_valid(stages)),
 trial_arm TEXT,
 costed_sessions TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(costed_sessions)),
 folded_revision INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS sdd_records_done ON sdd_records(done_at);
-- The implementer trial the options configured and how many tasks it has taken: one row, written
-- whenever the domain's trial changes.
CREATE TABLE IF NOT EXISTS implementer_trial (
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),
 state TEXT NOT NULL CHECK(json_valid(state))
);
