CREATE TABLE IF NOT EXISTS publish_queue (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
  platform TEXT NOT NULL CHECK(platform IN ('youtube','instagram')),
  title TEXT NOT NULL,
  description TEXT NOT NULL,
  scheduled_at INTEGER NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('scheduled','blocked','canceled','published')),
  error TEXT,
  published_url TEXT,
  output_size INTEGER NOT NULL,
  output_modified_ns INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS publish_queue_project_idx ON publish_queue(project_id, scheduled_at);
CREATE UNIQUE INDEX IF NOT EXISTS publish_queue_active_job_idx
  ON publish_queue(job_id, platform) WHERE status IN ('scheduled','published');

-- An edit, rerender, rejection, or referenced-asset rights revision revokes the
-- current project/job approval. Never quietly revive a previously queued handoff.
CREATE TRIGGER IF NOT EXISTS publish_queue_invalidate_project
AFTER UPDATE OF approval_status, render_path ON projects
WHEN NEW.approval_status IS NOT 'approved' OR OLD.render_path IS NOT NEW.render_path
BEGIN
  UPDATE publish_queue SET status='blocked',
    error='Project approval or render changed; review and schedule a new handoff',
    updated_at=CAST(strftime('%s','now') AS INTEGER)
  WHERE project_id=NEW.id AND status='scheduled';
END;

CREATE TRIGGER IF NOT EXISTS publish_queue_invalidate_job
AFTER UPDATE OF approval_status, status, output_path ON jobs
WHEN NEW.approval_status IS NOT 'approved' OR NEW.status!='completed'
  OR OLD.output_path IS NOT NEW.output_path
BEGIN
  UPDATE publish_queue SET status='blocked',
    error='Render approval or output changed; review and schedule a new handoff',
    updated_at=CAST(strftime('%s','now') AS INTEGER)
  WHERE job_id=NEW.id AND status='scheduled';
END;
