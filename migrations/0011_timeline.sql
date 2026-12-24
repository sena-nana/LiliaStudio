CREATE TABLE state_changes (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    key TEXT NOT NULL DEFAULT '',
    value TEXT NOT NULL DEFAULT '',
    target_type TEXT,
    target_id TEXT,
    note TEXT NOT NULL DEFAULT '',
    position INTEGER NOT NULL
);
CREATE INDEX idx_state_changes_event ON state_changes (event_id, position);
CREATE INDEX idx_state_changes_project ON state_changes (project_id);

ALTER TABLE relations ADD COLUMN start_event_id TEXT;
ALTER TABLE relations ADD COLUMN end_event_id TEXT;
ALTER TABLE axioms ADD COLUMN start_event_id TEXT;
ALTER TABLE axioms ADD COLUMN end_event_id TEXT;
ALTER TABLE characters ADD COLUMN voice TEXT NOT NULL DEFAULT '';
ALTER TABLE events ADD COLUMN undated INTEGER NOT NULL DEFAULT 0;

UPDATE events SET undated = 1 WHERE sort_key = 0 AND TRIM(time_label) = '';

-- 特质由累加的数值改为文字：原来的数值和原因写进说明。
INSERT INTO state_changes (id, project_id, event_id, entity_type, entity_id, kind, key, note, position)
SELECT id, project_id, source_event_id, 'character', character_id, 'trait', trait_name,
       CASE WHEN TRIM(reason) = '' THEN '' ELSE RTRIM(TRIM(reason), '。') || '，' END
           || '原数值 ' || PRINTF('%+g', ROUND(delta, 2)),
       ROW_NUMBER() OVER (PARTITION BY source_event_id ORDER BY created_at, id) - 1
FROM character_trait_deltas
WHERE deleted_at IS NULL;
