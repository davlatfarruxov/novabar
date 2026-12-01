//! SQLite persistence.
//!
//! Migrations are embedded SQL files applied in order and tracked with
//! `PRAGMA user_version`, each inside its own transaction.

use std::path::Path;

use novabar_core::{WidgetInstanceSpec, WidgetSize};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};

/// Ordered list of migrations. Index + 1 is the schema version.
const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_initial", include_str!("../../../migrations/0001_initial.sql")),
    ("0002_widget_state", include_str!("../../../migrations/0002_widget_state.sql")),
];

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("database schema version {found} is newer than this build supports ({supported})")]
    FutureSchema { found: i64, supported: i64 },
}

pub type Result<T> = std::result::Result<T, StorageError>;

pub struct Storage {
    conn: Connection,
}

impl Storage {
    /// Open (creating if needed) the database at `path` and run migrations.
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(2))?;
        let mut s = Self { conn };
        s.migrate()?;
        Ok(s)
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self.conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    fn migrate(&mut self) -> Result<()> {
        let current = self.schema_version()?;
        let supported = MIGRATIONS.len() as i64;
        if current > supported {
            return Err(StorageError::FutureSchema { found: current, supported });
        }
        for (i, (name, sql)) in MIGRATIONS.iter().enumerate().skip(current as usize) {
            let version = i as i64 + 1;
            tracing::info!(migration = name, version, "applying database migration");
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", version)?;
            tx.commit()?;
        }
        Ok(())
    }

    // ---- settings -------------------------------------------------------

    pub fn get_setting<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
            .optional()?;
        raw.map(|s| serde_json::from_str(&s).map_err(StorageError::from)).transpose()
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let json = serde_json::to_string(value)?;
        self.conn.execute(
            "INSERT INTO settings(key, value, updated_at) VALUES (?1, ?2, unixepoch())
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, json],
        )?;
        Ok(())
    }

    // ---- widget layout --------------------------------------------------

    /// Load the layout with each instance's saved state, in dock order.
    pub fn load_widgets(&self) -> Result<Vec<WidgetInstanceSpec>> {
        let mut stmt = self.conn.prepare(
            "SELECT w.instance_id, w.kind, w.size, w.visible, w.config, s.state
             FROM widget_instances w LEFT JOIN widget_state s USING (instance_id)
             ORDER BY w.position, w.instance_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (instance_id, kind, size, visible, config, state) = row?;
            out.push(WidgetInstanceSpec {
                instance_id,
                kind,
                size: parse_size(&size),
                visible,
                config: serde_json::from_str(&config).unwrap_or(serde_json::Value::Null),
                state: state.and_then(|s| serde_json::from_str(&s).ok()),
            });
        }
        Ok(out)
    }

    /// Persist the layout atomically; list order becomes position. Existing
    /// rows are updated in place (so their state survives), rows no longer in
    /// the list are deleted together with their state.
    pub fn save_widgets(&mut self, specs: &[WidgetInstanceSpec]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut upsert = tx.prepare(
                "INSERT INTO widget_instances(instance_id, kind, position, size, visible, config)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(instance_id) DO UPDATE SET
                    kind = excluded.kind, position = excluded.position, size = excluded.size,
                    visible = excluded.visible, config = excluded.config, updated_at = unixepoch()",
            )?;
            for (pos, s) in specs.iter().enumerate() {
                upsert.execute(params![
                    s.instance_id,
                    s.kind,
                    pos as i64,
                    size_str(s.size),
                    s.visible,
                    serde_json::to_string(&s.config)?,
                ])?;
            }
            let keep: Vec<String> = specs.iter().map(|s| s.instance_id.clone()).collect();
            let keep_json = serde_json::to_string(&keep)?;
            tx.execute(
                "DELETE FROM widget_instances WHERE instance_id NOT IN (SELECT value FROM json_each(?1))",
                [keep_json],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Save one instance's user data. The instance must already exist.
    pub fn save_widget_state(&self, instance_id: &str, state: &serde_json::Value) -> Result<()> {
        self.conn.execute(
            "INSERT INTO widget_state(instance_id, state, updated_at) VALUES (?1, ?2, unixepoch())
             ON CONFLICT(instance_id) DO UPDATE SET state = excluded.state, updated_at = excluded.updated_at",
            params![instance_id, serde_json::to_string(state)?],
        )?;
        Ok(())
    }

    // ---- metric history -------------------------------------------------

    pub fn insert_samples(&mut self, ts: i64, samples: &[(&str, f64)]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO metric_samples(ts, metric, value) VALUES (?1, ?2, ?3)",
            )?;
            for (metric, value) in samples {
                if value.is_finite() {
                    stmt.execute(params![ts, metric, value])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Samples for `metric` with `ts >= since`, oldest first.
    pub fn samples_since(&self, metric: &str, since: i64) -> Result<Vec<(i64, f64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT ts, value FROM metric_samples WHERE metric = ?1 AND ts >= ?2 ORDER BY ts",
        )?;
        let rows = stmt.query_map(params![metric, since], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<std::result::Result<_, _>>().map_err(Into::into)
    }

    /// Delete samples older than `before`. Returns the number of rows removed.
    pub fn prune_samples(&self, before: i64) -> Result<usize> {
        Ok(self.conn.execute("DELETE FROM metric_samples WHERE ts < ?1", [before])?)
    }
}

fn size_str(s: WidgetSize) -> &'static str {
    match s {
        WidgetSize::Small => "small",
        WidgetSize::Medium => "medium",
        WidgetSize::Large => "large",
    }
}

fn parse_size(s: &str) -> WidgetSize {
    match s {
        "small" => WidgetSize::Small,
        "large" => WidgetSize::Large,
        _ => WidgetSize::Medium,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use novabar_core::{AppSettings, DockEdge};

    fn spec(id: &str, kind: &str) -> WidgetInstanceSpec {
        WidgetInstanceSpec {
            instance_id: id.into(),
            kind: kind.into(),
            size: WidgetSize::Small,
            visible: true,
            config: serde_json::json!({"k": id}),
            state: None,
        }
    }

    #[test]
    fn migrates_to_latest() {
        let s = Storage::open_in_memory().unwrap();
        assert_eq!(s.schema_version().unwrap(), MIGRATIONS.len() as i64);
    }

    #[test]
    fn migrations_are_idempotent_on_reopen() {
        let dir = std::env::temp_dir().join(format!("novabar-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("db.sqlite");
        {
            let s = Storage::open(&path).unwrap();
            s.set_setting("x", &1).unwrap();
        }
        let s = Storage::open(&path).unwrap();
        assert_eq!(s.get_setting::<i32>("x").unwrap(), Some(1));
        drop(s);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_future_schema() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 99).unwrap();
        assert!(matches!(Storage::init(conn), Err(StorageError::FutureSchema { found: 99, .. })));
    }

    #[test]
    fn settings_roundtrip() {
        let s = Storage::open_in_memory().unwrap();
        assert_eq!(s.get_setting::<AppSettings>(AppSettings::STORAGE_KEY).unwrap(), None);
        let settings = AppSettings { edge: DockEdge::Bottom, ..Default::default() };
        s.set_setting(AppSettings::STORAGE_KEY, &settings).unwrap();
        s.set_setting(AppSettings::STORAGE_KEY, &settings).unwrap(); // upsert
        assert_eq!(s.get_setting(AppSettings::STORAGE_KEY).unwrap(), Some(settings));
    }

    #[test]
    fn widgets_roundtrip_in_order() {
        let mut s = Storage::open_in_memory().unwrap();
        let mut list = vec![spec("b", "system.cpu"), spec("a", "clock")];
        list[1].visible = false;
        list[1].size = WidgetSize::Large;
        s.save_widgets(&list).unwrap();
        assert_eq!(s.load_widgets().unwrap(), list);
        list.reverse();
        s.save_widgets(&list).unwrap();
        assert_eq!(s.load_widgets().unwrap(), list);
    }

    #[test]
    fn state_survives_layout_saves_and_is_deleted_with_instance() {
        let mut s = Storage::open_in_memory().unwrap();
        let list = vec![spec("notes#0", "productivity.notes"), spec("cpu#1", "system.cpu")];
        s.save_widgets(&list).unwrap();
        s.save_widget_state("notes#0", &serde_json::json!({"text": "hello"})).unwrap();
        // Reorder: state must survive.
        let reordered = vec![list[1].clone(), list[0].clone()];
        s.save_widgets(&reordered).unwrap();
        let loaded = s.load_widgets().unwrap();
        assert_eq!(loaded[1].instance_id, "notes#0");
        assert_eq!(loaded[1].state, Some(serde_json::json!({"text": "hello"})));
        assert_eq!(loaded[0].state, None);
        // Remove the notes widget: its state goes with it.
        s.save_widgets(&reordered[..1]).unwrap();
        let n: i64 = s.conn.query_row("SELECT count(*) FROM widget_state", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        // State for an unknown instance is rejected by the foreign key.
        assert!(s.save_widget_state("ghost", &serde_json::json!({})).is_err());
    }

    #[test]
    fn metric_history_and_pruning() {
        let mut s = Storage::open_in_memory().unwrap();
        s.insert_samples(100, &[("cpu", 10.0), ("ram", f64::NAN)]).unwrap();
        s.insert_samples(200, &[("cpu", 20.0)]).unwrap();
        assert_eq!(s.samples_since("cpu", 0).unwrap(), vec![(100, 10.0), (200, 20.0)]);
        assert!(s.samples_since("ram", 0).unwrap().is_empty(), "NaN must not be stored");
        assert_eq!(s.prune_samples(150).unwrap(), 1);
        assert_eq!(s.samples_since("cpu", 0).unwrap(), vec![(200, 20.0)]);
    }
}
