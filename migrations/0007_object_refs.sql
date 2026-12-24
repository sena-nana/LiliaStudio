CREATE TABLE object_refs (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    source_type TEXT NOT NULL,
    source_id TEXT NOT NULL,
    field TEXT NOT NULL,
    target_type TEXT NOT NULL,
    target_id TEXT NOT NULL,
    PRIMARY KEY (source_type, source_id, field, target_type, target_id)
);
CREATE INDEX idx_object_refs_target ON object_refs (target_type, target_id);
CREATE INDEX idx_object_refs_project ON object_refs (project_id);
