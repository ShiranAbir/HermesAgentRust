//! Durable delivery-obligation ledger for gateway final responses.
//!
//! Mirrors the store half of the pinned `gateway/delivery_ledger.py`: an obligation is
//! recorded as `pending` before a send, moves to `attempting` right before the await, and ends
//! `delivered` only on a successful send or `failed` on a definitive rejection. Attempts are
//! capped and stale rows expire to `abandoned`, which is kept briefly before pruning. The
//! upstream owner-pid liveness, coordination claims, redelivery markers and backoff timers are
//! not ported here; this is the durable row store the router can build on.

use std::fs;
use std::path::PathBuf;

use hermes_runtime::AdapterError;
use rusqlite::{Connection, OptionalExtension, params};

use crate::connect;

/// Upstream `MAX_ATTEMPTS`.
pub const MAX_ATTEMPTS: u32 = 3;
/// Upstream `STALE_AFTER_SECONDS`: a row untouched this long expires.
pub const STALE_AFTER_SECONDS: f64 = 24.0 * 60.0 * 60.0;
/// How long a terminal `abandoned` row is kept before pruning.
pub const ABANDONED_RETENTION_SECONDS: f64 = 24.0 * 60.0 * 60.0;

/// One delivery-obligation state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryState {
    Pending,
    Attempting,
    Delivered,
    Failed,
    Abandoned,
}

impl DeliveryState {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "pending" => Self::Pending,
            "attempting" => Self::Attempting,
            "delivered" => Self::Delivered,
            "failed" => Self::Failed,
            "abandoned" => Self::Abandoned,
            _ => return None,
        })
    }
}

/// One stored delivery obligation.
#[derive(Clone, Debug, PartialEq)]
pub struct DeliveryLedgerRecord {
    pub id: String,
    pub target: String,
    pub job_id: Option<String>,
    pub state: DeliveryState,
    pub attempts: u32,
    pub created_at: f64,
    pub updated_at: f64,
    pub last_error: Option<String>,
    pub next_attempt_at: Option<f64>,
}

/// Profile-scoped delivery ledger beside the session database.
#[derive(Clone, Debug)]
pub struct SqliteDeliveryLedger {
    db_path: PathBuf,
}

const SELECT: &str = "SELECT id, target, job_id, state, attempts, created_at, updated_at, \
     last_error, next_attempt_at FROM delivery_ledger";

fn record(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeliveryLedgerRecord> {
    let state: String = row.get(3)?;
    let state = DeliveryState::parse(&state).ok_or_else(|| {
        rusqlite::Error::InvalidParameterName(format!("unknown ledger state: {state}"))
    })?;
    Ok(DeliveryLedgerRecord {
        id: row.get(0)?,
        target: row.get(1)?,
        job_id: row.get(2)?,
        state,
        attempts: row.get::<_, i64>(4)? as u32,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        last_error: row.get(7)?,
        next_attempt_at: row.get(8)?,
    })
}

impl SqliteDeliveryLedger {
    /// Bind the ledger under `root`. Nothing is created until the first write.
    pub fn open(root: PathBuf) -> Self {
        Self {
            db_path: root.join("sessions.sqlite3"),
        }
    }

    fn connection(&self) -> Result<Connection, AdapterError> {
        if let Some(parent) = self.db_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let connection = connect(&self.db_path)?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS delivery_ledger (
                id TEXT PRIMARY KEY NOT NULL,
                target TEXT NOT NULL,
                job_id TEXT,
                state TEXT NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0,
                created_at REAL NOT NULL,
                updated_at REAL NOT NULL,
                last_error TEXT,
                next_attempt_at REAL
            );
            CREATE INDEX IF NOT EXISTS delivery_ledger_due
                ON delivery_ledger(state, next_attempt_at);",
        )?;
        Ok(connection)
    }

    fn existing(&self) -> Result<Option<Connection>, AdapterError> {
        if !self.db_path.exists() {
            return Ok(None);
        }
        Ok(Some(self.connection()?))
    }

    /// `record_obligation`: insert a `pending` row, or leave the existing row untouched.
    /// Returns whether a new row was created.
    pub fn record(
        &self,
        id: &str,
        target: &str,
        job_id: Option<&str>,
        now: f64,
    ) -> Result<bool, AdapterError> {
        let connection = self.connection()?;
        let inserted = connection.execute(
            "INSERT OR IGNORE INTO delivery_ledger(
                id, target, job_id, state, attempts, created_at, updated_at)
             VALUES (?1, ?2, ?3, 'pending', 0, ?4, ?4)",
            params![id, target, job_id, now],
        )?;
        Ok(inserted == 1)
    }

    /// `mark_attempting`: count one attempt and move the row to `attempting`.
    pub fn mark_attempting(&self, id: &str, now: f64) -> Result<(), AdapterError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE delivery_ledger
             SET state = 'attempting', attempts = attempts + 1, updated_at = ?2,
                 next_attempt_at = NULL
             WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }

    /// `mark_delivered`: only a successful send reaches this state.
    pub fn mark_delivered(&self, id: &str, now: f64) -> Result<(), AdapterError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE delivery_ledger
             SET state = 'delivered', updated_at = ?2, last_error = NULL,
                 next_attempt_at = NULL
             WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }

    /// `mark_failed`: record the rejection and its retry time; the third attempt abandons the row.
    pub fn mark_failed(
        &self,
        id: &str,
        error: &str,
        next_attempt_at: Option<f64>,
        now: f64,
    ) -> Result<(), AdapterError> {
        let connection = self.connection()?;
        let attempts: Option<i64> = connection
            .query_row(
                "SELECT attempts FROM delivery_ledger WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(attempts) = attempts else {
            return Ok(());
        };
        let state = if attempts >= i64::from(MAX_ATTEMPTS) {
            "abandoned"
        } else {
            "failed"
        };
        connection.execute(
            "UPDATE delivery_ledger
             SET state = ?2, updated_at = ?3, last_error = ?4, next_attempt_at = ?5
             WHERE id = ?1",
            params![id, state, now, error, next_attempt_at],
        )?;
        Ok(())
    }

    /// `mark_abandoned`: give up without another attempt.
    pub fn mark_abandoned(&self, id: &str, now: f64) -> Result<(), AdapterError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE delivery_ledger
             SET state = 'abandoned', updated_at = ?2, next_attempt_at = NULL
             WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }

    /// Rows that are due for delivery now, oldest first.
    pub fn due(&self, now: f64, limit: u32) -> Result<Vec<DeliveryLedgerRecord>, AdapterError> {
        let Some(connection) = self.existing()? else {
            return Ok(Vec::new());
        };
        let mut statement = connection.prepare(&format!(
            "{SELECT} WHERE state IN ('pending', 'failed') \
             AND (next_attempt_at IS NULL OR next_attempt_at <= ?1) \
             ORDER BY created_at ASC LIMIT ?2"
        ))?;
        let rows = statement.query_map(params![now, limit], record)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(AdapterError::from)
    }

    /// Every stored row, oldest first.
    pub fn list(&self) -> Result<Vec<DeliveryLedgerRecord>, AdapterError> {
        let Some(connection) = self.existing()? else {
            return Ok(Vec::new());
        };
        let mut statement = connection.prepare(&format!("{SELECT} ORDER BY created_at ASC"))?;
        let rows = statement.query_map([], record)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(AdapterError::from)
    }

    /// One row by id.
    pub fn get(&self, id: &str) -> Result<Option<DeliveryLedgerRecord>, AdapterError> {
        let Some(connection) = self.existing()? else {
            return Ok(None);
        };
        connection
            .query_row(&format!("{SELECT} WHERE id = ?1"), [id], record)
            .optional()
            .map_err(AdapterError::from)
    }

    /// `recover_interrupted`: a row left `attempting` by a dead gateway becomes `failed` with a
    /// retry time, since the platform may or may not have accepted it.
    pub fn recover_interrupted(&self, now: f64) -> Result<u32, AdapterError> {
        let Some(connection) = self.existing()? else {
            return Ok(0);
        };
        let updated = connection.execute(
            "UPDATE delivery_ledger
             SET state = 'failed', updated_at = ?1, next_attempt_at = ?1,
                 last_error = 'gateway restarted during delivery; the platform may have accepted it'
             WHERE state = 'attempting'",
            [now],
        )?;
        Ok(updated as u32)
    }

    /// Expire stale rows to `abandoned`, then prune old delivered/abandoned rows.
    pub fn prune(&self, now: f64) -> Result<(), AdapterError> {
        let Some(connection) = self.existing()? else {
            return Ok(());
        };
        connection.execute(
            "UPDATE delivery_ledger
             SET state = 'abandoned', updated_at = ?1, next_attempt_at = NULL
             WHERE state IN ('pending', 'failed', 'attempting') AND updated_at < ?2",
            params![now, now - STALE_AFTER_SECONDS],
        )?;
        connection.execute(
            "DELETE FROM delivery_ledger
             WHERE state IN ('delivered', 'abandoned') AND updated_at < ?1",
            [now - ABANDONED_RETENTION_SECONDS],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, SqliteDeliveryLedger) {
        let temporary = tempfile::tempdir().unwrap();
        let store = SqliteDeliveryLedger::open(temporary.path().to_owned());
        (temporary, store)
    }

    #[test]
    fn records_attempts_and_delivers() {
        let (_temporary, store) = store();
        assert!(store.record("d1", "telegram:1", None, 100.0).unwrap());
        assert!(!store.record("d1", "telegram:1", None, 101.0).unwrap());
        store.mark_attempting("d1", 102.0).unwrap();
        let row = store.get("d1").unwrap().unwrap();
        assert_eq!(row.state, DeliveryState::Attempting);
        assert_eq!(row.attempts, 1);
        store.mark_delivered("d1", 103.0).unwrap();
        let row = store.get("d1").unwrap().unwrap();
        assert_eq!(row.state, DeliveryState::Delivered);
        assert_eq!(row.next_attempt_at, None);
    }

    #[test]
    fn failures_retry_and_abandon_at_the_cap() {
        let (_temporary, store) = store();
        store
            .record("d1", "telegram:1", Some("job"), 100.0)
            .unwrap();
        for attempt in 1..=MAX_ATTEMPTS {
            store
                .mark_attempting("d1", 100.0 + f64::from(attempt))
                .unwrap();
            store
                .mark_failed(
                    "d1",
                    "rate limited",
                    Some(200.0),
                    100.0 + f64::from(attempt),
                )
                .unwrap();
            let row = store.get("d1").unwrap().unwrap();
            assert_eq!(row.attempts, attempt);
            if attempt < MAX_ATTEMPTS {
                assert_eq!(row.state, DeliveryState::Failed);
                assert_eq!(row.next_attempt_at, Some(200.0));
            } else {
                assert_eq!(row.state, DeliveryState::Abandoned);
            }
        }
    }

    #[test]
    fn due_rows_respect_the_retry_time_and_order() {
        let (_temporary, store) = store();
        store.record("late", "telegram:1", None, 200.0).unwrap();
        store.record("early", "telegram:2", None, 100.0).unwrap();
        store.record("later", "telegram:3", None, 300.0).unwrap();
        store.mark_attempting("later", 301.0).unwrap();
        store.mark_failed("later", "x", Some(500.0), 301.0).unwrap();
        let due = store.due(400.0, 10).unwrap();
        assert_eq!(
            due.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            vec!["early", "late"]
        );
    }

    #[test]
    fn interrupted_rows_are_recovered_and_stale_rows_expire() {
        let (_temporary, store) = store();
        store.record("crashed", "telegram:1", None, 100.0).unwrap();
        store.mark_attempting("crashed", 101.0).unwrap();
        assert_eq!(store.recover_interrupted(150.0).unwrap(), 1);
        let row = store.get("crashed").unwrap().unwrap();
        assert_eq!(row.state, DeliveryState::Failed);
        assert_eq!(row.next_attempt_at, Some(150.0));

        store.record("stale", "telegram:2", None, 200.0).unwrap();
        store.prune(200.0 + STALE_AFTER_SECONDS + 1.0).unwrap();
        assert_eq!(
            store.get("stale").unwrap().unwrap().state,
            DeliveryState::Abandoned
        );
    }
}
