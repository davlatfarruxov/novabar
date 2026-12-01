-- NovaBar schema v2: per-instance user data (notes text, to-do items...),
-- kept apart from configuration so settings resets never destroy user content.
CREATE TABLE IF NOT EXISTS widget_state (
    instance_id TEXT PRIMARY KEY NOT NULL
        REFERENCES widget_instances(instance_id) ON DELETE CASCADE,
    state       TEXT NOT NULL CHECK (json_valid(state)),
    updated_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
