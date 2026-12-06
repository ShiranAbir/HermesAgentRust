//! Durable `/v1/runs` idempotency reservations and run status records.
//!
//! Mirrors the pinned `gateway/platforms/api_server_run_idempotency.py`: a unique
//! `(scope, key)` row inserted inside `BEGIN IMMEDIATE`, so separate workers cannot
//! both admit one request. Only fingerprints and the public run status are stored,
//! never request bodies or credentials. Every method blocks on SQLite: call them
//! from `spawn_blocking` or a dedicated thread, never from the async executor.

use std::{fs, io, path::PathBuf};

use hermes_runtime::AdapterError;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::Value;

use crate::connect;

/// Upstream `RunIdempotencyStore.RETENTION_SECONDS`.
pub const RETENTION_SECONDS: f64 = 24.0 * 60.0 * 60.0;

/// Upstream `TERMINAL_STATUSES`: only these rows are ever pruned.
const TERMINAL: [&str; 4] = ["completed", "failed", "cancelled", "interrupted"];

/// One stored run: its public status and the process that was driving it.
#[derive(Clone, Debug, PartialEq)]
pub struct RunRecord {
    pub run_id: String,
    pub status: Value,
    pub owner_pid: i64,
    /// Opaque start-time fingerprint of the owner process; empty when unknown.
    pub owner_started: String,
    pub updated_at: f64,
}

/// What `reserve` found.
#[derive(Debug, PartialEq)]
pub enum Reservation {
    Created,
    /// The key already names a run with the same fingerprint.
    Reused(RunRecord),
    /// The key names a run with a different fingerprint.
    Conflict(RunRecord),
}

/// What `lookup` found without reserving.
#[derive(Debug, PartialEq)]
pub enum Lookup {
    Missing,
    Reused(RunRecord),
    Conflict(RunRecord),
}

/// Profile-scoped store beside the session database.
#[derive(Clone, Debug)]
pub struct SqliteRunStore {
    db_path: PathBuf,
    retention: f64,
}

const SELECT_BY_KEY: &str = "SELECT fingerprint, run_id, status_json, owner_pid, owner_started, \
     updated_at FROM run_idempotency WHERE scope = ?1 AND idempotency_key = ?2";

fn invalid(error: impl std::error::Error + Send + Sync + 'static) -> AdapterError {
    AdapterError::from(io::Error::new(io::ErrorKind::InvalidData, error))
}

fn record(row: &rusqlite::Row<'_>, offset: usize) -> Result<RunRecord, AdapterError> {
    let status: String = row.get(offset + 1)?;
    Ok(RunRecord {
        run_id: row.get(offset)?,
        status: serde_json::from_str(&status).map_err(invalid)?,
        owner_pid: row.get(offset + 2)?,
        owner_started: row.get(offset + 3)?,
        updated_at: row.get(offset + 4)?,
    })
}

impl SqliteRunStore {
    /// Bind the store under `root` with a retention window. Nothing is created
    /// until the first reservation, so a gateway that never sees a keyed run
    /// leaves no database behind; reads before then find nothing.
    pub fn open(root: PathBuf, retention_seconds: f64) -> Result<Self, AdapterError> {
        let root = root.canonicalize().unwrap_or(root);
        Ok(Self {
            db_path: root.join("sessions.sqlite3"),
            retention: retention_seconds,
        })
    }

    /// Retention window in seconds.
    pub fn retention_seconds(&self) -> f64 {
        self.retention
    }

    /// The connection for a read: `None` while the database does not exist yet.
    fn existing(&self) -> Result<Option<rusqlite::Connection>, AdapterError> {
        if !self.db_path.exists() {
            return Ok(None);
        }
        self.connection().map(Some)
    }

    fn connection(&self) -> Result<rusqlite::Connection, AdapterError> {
        if let Some(parent) = self.db_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let connection = connect(&self.db_path)?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS run_idempotency (
                scope TEXT NOT NULL,
                idempotency_key TEXT NOT NULL,
                fingerprint TEXT NOT NULL,
                run_id TEXT NOT NULL,
                status_json TEXT NOT NULL,
                owner_pid INTEGER NOT NULL DEFAULT 0,
                owner_started TEXT NOT NULL DEFAULT '',
                created_at REAL NOT NULL,
                updated_at REAL NOT NULL,
                PRIMARY KEY (scope, idempotency_key)
            );
            CREATE UNIQUE INDEX IF NOT EXISTS run_idempotency_run_id
                ON run_idempotency(run_id);",
        )?;
        Ok(connection)
    }

    /// Upstream `_prune_stale_terminal_locked`: aged rows go only once their run
    /// is terminal, since a long turn may outlive the retention window.
    fn prune(&self, connection: &rusqlite::Connection, now: f64) -> Result<(), AdapterError> {
        let mut statement = connection.prepare(
            "SELECT scope, idempotency_key, status_json FROM run_idempotency
             WHERE updated_at < ?1",
        )?;
        let stale = statement
            .query_map([now - self.retention], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (scope, key, status) in stale {
            let terminal = serde_json::from_str::<Value>(&status)
                .ok()
                .and_then(|status| status["status"].as_str().map(|s| TERMINAL.contains(&s)))
                .unwrap_or(false);
            if terminal {
                connection.execute(
                    "DELETE FROM run_idempotency WHERE scope = ?1 AND idempotency_key = ?2",
                    params![scope, key],
                )?;
            }
        }
        Ok(())
    }

    /// Atomically reserve a `(scope, key, fingerprint)` for a new run.
    pub fn reserve(
        &self,
        (scope, key, fingerprint): (&str, &str, &str),
        run_id: &str,
        status: &Value,
        owner: (i64, &str),
        now: f64,
    ) -> Result<Reservation, AdapterError> {
        let mut connection = self.connection()?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.prune(&transaction, now)?;
        let existing = transaction
            .query_row(SELECT_BY_KEY, params![scope, key], |row| {
                Ok((row.get::<_, String>(0)?, record(row, 1)))
            })
            .optional()?;
        if let Some((stored, found)) = existing {
            let found = found?;
            transaction.commit()?;
            return Ok(if stored == fingerprint {
                Reservation::Reused(found)
            } else {
                Reservation::Conflict(found)
            });
        }
        transaction.execute(
            "INSERT INTO run_idempotency(scope, idempotency_key, fingerprint, run_id,
                 status_json, owner_pid, owner_started, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![
                scope,
                key,
                fingerprint,
                run_id,
                status.to_string(),
                owner.0,
                owner.1,
                now
            ],
        )?;
        transaction.commit()?;
        Ok(Reservation::Created)
    }

    /// Classify a key against a fingerprint without reserving.
    pub fn lookup(
        &self,
        scope: &str,
        key: &str,
        fingerprint: &str,
        now: f64,
    ) -> Result<Lookup, AdapterError> {
        let Some(mut connection) = self.existing()? else {
            return Ok(Lookup::Missing);
        };
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.prune(&transaction, now)?;
        let existing = transaction
            .query_row(SELECT_BY_KEY, params![scope, key], |row| {
                Ok((row.get::<_, String>(0)?, record(row, 1)))
            })
            .optional()?;
        transaction.commit()?;
        Ok(match existing {
            None => Lookup::Missing,
            Some((stored, found)) if stored == fingerprint => Lookup::Reused(found?),
            Some((_, found)) => Lookup::Conflict(found?),
        })
    }

    /// One durable run inside its authenticated scope.
    pub fn status_for_run(
        &self,
        scope: &str,
        run_id: &str,
    ) -> Result<Option<RunRecord>, AdapterError> {
        let Some(connection) = self.existing()? else {
            return Ok(None);
        };
        connection
            .query_row(
                "SELECT run_id, status_json, owner_pid, owner_started, updated_at
                 FROM run_idempotency WHERE scope = ?1 AND run_id = ?2",
                params![scope, run_id],
                |row| Ok(record(row, 0)),
            )
            .optional()?
            .transpose()
    }

    pub fn owns_run(&self, scope: &str, run_id: &str) -> Result<bool, AdapterError> {
        let Some(connection) = self.existing()? else {
            return Ok(false);
        };
        Ok(connection
            .query_row(
                "SELECT 1 FROM run_idempotency WHERE scope = ?1 AND run_id = ?2",
                params![scope, run_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn update_status(
        &self,
        run_id: &str,
        status: &Value,
        now: f64,
    ) -> Result<(), AdapterError> {
        self.connection()?.execute(
            "UPDATE run_idempotency SET status_json = ?1, updated_at = ?2 WHERE run_id = ?3",
            params![status.to_string(), now, run_id],
        )?;
        Ok(())
    }

    /// Release a reservation whose run was refused before it existed.
    pub fn forget(&self, scope: &str, key: &str) -> Result<(), AdapterError> {
        let Some(connection) = self.existing()? else {
            return Ok(());
        };
        connection.execute(
            "DELETE FROM run_idempotency WHERE scope = ?1 AND idempotency_key = ?2",
            params![scope, key],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn store(retention: f64) -> (tempfile::TempDir, SqliteRunStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteRunStore::open(dir.path().to_path_buf(), retention).unwrap();
        (dir, store)
    }

    fn reserve(
        store: &SqliteRunStore,
        key: &str,
        fingerprint: &str,
        run: &str,
        now: f64,
    ) -> Reservation {
        store
            .reserve(
                ("scope", key, fingerprint),
                run,
                &json!({"status": "queued"}),
                (7, "t"),
                now,
            )
            .unwrap()
    }

    #[test]
    fn a_key_reserves_once_and_survives_reopening() {
        let (dir, store) = store(100.0);
        assert_eq!(
            reserve(&store, "k", "fp", "run_1", 10.0),
            Reservation::Created
        );
        let reopened = SqliteRunStore::open(dir.path().to_path_buf(), 100.0).unwrap();
        let Reservation::Reused(found) = reserve(&reopened, "k", "fp", "run_2", 11.0) else {
            panic!("expected a replay");
        };
        assert_eq!(found.run_id, "run_1");
        assert_eq!((found.owner_pid, found.owner_started.as_str()), (7, "t"));
        assert!(matches!(
            reserve(&reopened, "k", "other", "run_3", 12.0),
            Reservation::Conflict(_)
        ));
        assert_eq!(
            reopened.lookup("scope", "k", "fp", 12.0).unwrap(),
            Lookup::Reused(found)
        );
        assert_eq!(
            reopened.lookup("scope", "nope", "fp", 12.0).unwrap(),
            Lookup::Missing
        );
        assert_eq!(
            reopened.lookup("elsewhere", "k", "fp", 12.0).unwrap(),
            Lookup::Missing
        );
    }

    #[test]
    fn only_terminal_rows_expire() {
        let (_dir, store) = store(100.0);
        reserve(&store, "live", "fp", "run_live", 0.0);
        reserve(&store, "done", "fp", "run_done", 0.0);
        store
            .update_status("run_done", &json!({"status": "completed"}), 1.0)
            .unwrap();
        // Inside the window both still replay.
        assert!(matches!(
            store.lookup("scope", "done", "fp", 100.0).unwrap(),
            Lookup::Reused(_)
        ));
        // Past it the terminal row is gone and the key admits a new run; the
        // unfinished run keeps its reservation.
        assert_eq!(
            store.lookup("scope", "done", "fp", 102.0).unwrap(),
            Lookup::Missing
        );
        assert!(matches!(
            store.lookup("scope", "live", "fp", 500.0).unwrap(),
            Lookup::Reused(_)
        ));
        assert_eq!(
            reserve(&store, "done", "fp2", "run_new", 103.0),
            Reservation::Created
        );
    }

    #[test]
    fn status_and_ownership_are_scoped_and_forgettable() {
        let (_dir, store) = store(100.0);
        reserve(&store, "k", "fp", "run_1", 0.0);
        assert!(store.owns_run("scope", "run_1").unwrap());
        assert!(!store.owns_run("other", "run_1").unwrap());
        assert!(store.status_for_run("other", "run_1").unwrap().is_none());
        store
            .update_status("run_1", &json!({"status": "running"}), 5.0)
            .unwrap();
        let found = store.status_for_run("scope", "run_1").unwrap().unwrap();
        assert_eq!(found.status["status"], "running");
        assert_eq!(found.updated_at, 5.0);
        store.forget("scope", "k").unwrap();
        assert!(store.status_for_run("scope", "run_1").unwrap().is_none());
    }
}
