PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS projects (
  id TEXT PRIMARY KEY, title TEXT NOT NULL, channel_profile TEXT NOT NULL,
  status TEXT NOT NULL, target_duration INTEGER NOT NULL,
  timeline_json TEXT, render_path TEXT, approval_status TEXT,
  approval_note TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS assets (
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  file_name TEXT NOT NULL, path TEXT NOT NULL, duration REAL NOT NULL,
  width INTEGER NOT NULL, height INTEGER NOT NULL, has_audio INTEGER NOT NULL,
  source TEXT NOT NULL DEFAULT '', rights_basis TEXT NOT NULL DEFAULT 'unresolved',
  allowed_platforms TEXT NOT NULL DEFAULT '[]', commercial_use_allowed INTEGER NOT NULL DEFAULT 0,
  attribution_required INTEGER NOT NULL DEFAULT 0, permission_evidence TEXT NOT NULL DEFAULT '',
  expiry_date TEXT, review_status TEXT NOT NULL DEFAULT 'unresolved', UNIQUE(project_id,path)
);
CREATE TABLE IF NOT EXISTS jobs (
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  status TEXT NOT NULL, output_path TEXT NOT NULL, error TEXT,
  started_at TEXT NOT NULL, finished_at TEXT,
  render_config_json TEXT NOT NULL DEFAULT '{}', exit_status INTEGER,
  approval_status TEXT, approval_note TEXT
);

CREATE TABLE IF NOT EXISTS style_references (
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL UNIQUE REFERENCES projects(id) ON DELETE CASCADE,
  file_name TEXT NOT NULL, path TEXT NOT NULL, report_json TEXT NOT NULL,
  created_at TEXT NOT NULL
);
