CREATE TABLE IF NOT EXISTS lifecycle_summaries(
 task_id TEXT PRIMARY KEY REFERENCES lifecycle_tasks(task_id),
 revision INTEGER NOT NULL CHECK(revision BETWEEN 1 AND 9007199254740991),
 lifecycle TEXT NOT NULL CHECK(json_valid(lifecycle)),
 kept TEXT NOT NULL CHECK(json_valid(kept))
);
CREATE TRIGGER IF NOT EXISTS lifecycle_summary_of_ended_task BEFORE INSERT ON lifecycle_summaries
 WHEN NOT EXISTS(SELECT 1 FROM lifecycle_tasks l JOIN tasks t ON t.id=l.task_id WHERE l.task_id=NEW.task_id AND l.revision=NEW.revision AND t.state IN('done','cancelled'))
 BEGIN SELECT RAISE(ABORT,'only an ended task at its revision is summarized'); END;
CREATE TRIGGER IF NOT EXISTS lifecycle_summary_moves_forward BEFORE UPDATE ON lifecycle_summaries
 WHEN NEW.task_id<>OLD.task_id OR NEW.revision<=OLD.revision
   OR NOT EXISTS(SELECT 1 FROM lifecycle_tasks l JOIN tasks t ON t.id=l.task_id WHERE l.task_id=NEW.task_id AND l.revision=NEW.revision AND t.state IN('done','cancelled'))
 BEGIN SELECT RAISE(ABORT,'a summary only moves forward, to an ended task at its revision'); END;
CREATE TRIGGER IF NOT EXISTS lifecycle_summary_retained BEFORE DELETE ON lifecycle_summaries
 BEGIN SELECT RAISE(ABORT,'lifecycle summary is retained'); END;
