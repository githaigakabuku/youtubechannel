CREATE TABLE IF NOT EXISTS sources (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  asset_id TEXT NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  path TEXT NOT NULL,
  file_name TEXT NOT NULL,
  duration_ms INTEGER NOT NULL,
  width INTEGER NOT NULL,
  height INTEGER NOT NULL,
  file_size INTEGER NOT NULL,
  modified_at TEXT NOT NULL,
  probe_json TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE(project_id, path)
);
CREATE TABLE IF NOT EXISTS analysis_jobs (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
  state TEXT NOT NULL,
  stage TEXT NOT NULL,
  progress REAL NOT NULL DEFAULT 0,
  error TEXT,
  ai_cost_usd REAL NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  finished_at TEXT
);
CREATE INDEX IF NOT EXISTS analysis_jobs_queue_idx ON analysis_jobs(state, created_at);
CREATE TABLE IF NOT EXISTS transcription_chunks (
  source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
  chunk_index INTEGER NOT NULL,
  start_ms INTEGER NOT NULL,
  end_ms INTEGER NOT NULL,
  segments_json TEXT NOT NULL,
  completed_at TEXT NOT NULL,
  PRIMARY KEY(source_id, chunk_index)
);
CREATE TABLE IF NOT EXISTS transcript_segments (
  id INTEGER PRIMARY KEY,
  source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
  start_ms INTEGER NOT NULL,
  end_ms INTEGER NOT NULL,
  text TEXT NOT NULL,
  words_json TEXT,
  UNIQUE(source_id, start_ms, end_ms, text)
);
CREATE INDEX IF NOT EXISTS transcript_segments_source_time_idx ON transcript_segments(source_id, start_ms);
CREATE TABLE IF NOT EXISTS candidates (
  id TEXT PRIMARY KEY,
  analysis_job_id TEXT NOT NULL REFERENCES analysis_jobs(id) ON DELETE CASCADE,
  source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
  start_ms INTEGER NOT NULL,
  end_ms INTEGER NOT NULL,
  score REAL NOT NULL,
  why_watch TEXT NOT NULL,
  hook TEXT NOT NULL,
  context_needed TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'proposed',
  provider TEXT NOT NULL,
  created_at TEXT NOT NULL,
  CHECK(start_ms >= 0 AND end_ms > start_ms)
);
CREATE INDEX IF NOT EXISTS candidates_rank_idx ON candidates(analysis_job_id, score DESC);
CREATE TABLE IF NOT EXISTS candidate_window_cache (
  cache_key TEXT PRIMARY KEY,
  response_json TEXT NOT NULL,
  provider TEXT NOT NULL,
  input_tokens INTEGER NOT NULL DEFAULT 0,
  output_tokens INTEGER NOT NULL DEFAULT 0,
  cost_usd REAL NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL
);
