-- NovaBar schema v1.
-- Settings are small JSON documents keyed by name (forward-compatible via serde defaults).
CREATE TABLE IF NOT EXISTS settings (
    key         TEXT PRIMARY KEY NOT NULL,
    value       TEXT NOT NULL CHECK (json_valid(value)),
    updated_at  INTEGER NOT NULL DEFAULT (unixepoch())
);

-- Widgets placed in the dock, in display order.
CREATE TABLE IF NOT EXISTS widget_instances (
    instance_id TEXT PRIMARY KEY NOT NULL,
    kind        TEXT NOT NULL,
    position    INTEGER NOT NULL,
    size        TEXT NOT NULL DEFAULT 'medium' CHECK (size IN ('small', 'medium', 'large')),
    visible     INTEGER NOT NULL DEFAULT 1 CHECK (visible IN (0, 1)),
    config      TEXT NOT NULL DEFAULT 'null' CHECK (json_valid(config)),
    created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX IF NOT EXISTS idx_widget_instances_position ON widget_instances(position);

-- Non-secret integration configuration. Secrets (API keys, OAuth tokens) are
-- never stored here; they go to the OS credential vault and are referenced by name.
CREATE TABLE IF NOT EXISTS integrations (
    provider        TEXT PRIMARY KEY NOT NULL,
    enabled         INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    config          TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(config)),
    credential_ref  TEXT,
    updated_at      INTEGER NOT NULL DEFAULT (unixepoch())
);

-- Down-sampled historical statistics (one row per metric per minute).
CREATE TABLE IF NOT EXISTS metric_samples (
    ts      INTEGER NOT NULL,
    metric  TEXT NOT NULL,
    value   REAL NOT NULL,
    PRIMARY KEY (metric, ts)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_metric_samples_ts ON metric_samples(ts);
