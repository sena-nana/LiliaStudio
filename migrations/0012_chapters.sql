CREATE TABLE chapters (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    position INTEGER NOT NULL,
    event_id TEXT,
    body TEXT NOT NULL,
    check_json TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);
CREATE INDEX idx_chapters_project ON chapters (project_id, position);

CREATE TABLE chapter_findings (
    id TEXT PRIMARY KEY,
    chapter_id TEXT NOT NULL REFERENCES chapters(id) ON DELETE CASCADE,
    quote TEXT NOT NULL,
    note TEXT NOT NULL,
    basis TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    entity_title TEXT NOT NULL,
    resolution TEXT NOT NULL DEFAULT 'open',
    reason TEXT NOT NULL DEFAULT '',
    position INTEGER NOT NULL
);
CREATE INDEX idx_chapter_findings_chapter ON chapter_findings (chapter_id, position);
