CREATE TRIGGER IF NOT EXISTS lifecycle_event_retained BEFORE DELETE ON lifecycle_events
 BEGIN SELECT RAISE(ABORT,'lifecycle journal is retained'); END;
