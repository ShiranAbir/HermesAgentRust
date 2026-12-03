#![forbid(unsafe_code)]

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use hermes_contracts::{Message, SessionId};
use hermes_runtime::{AdapterError, Session};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

pub struct SqliteSession {
    id: SessionId,
    db_path: PathBuf,
    lock: Arc<File>,
}

impl SqliteSession {
    pub async fn open(root: PathBuf, id: SessionId, resume: bool) -> Result<Self, AdapterError> {
        tokio::task::spawn_blocking(move || {
            let lock_dir = root.join("locks");
            fs::create_dir_all(&lock_dir)?;
            let db_path = root.join("sessions.sqlite3");
            let spelling = id.as_str();
            // Keep existing UUID locks compatible with the original fixture build.
            let lock_name =
                if uuid::Uuid::parse_str(spelling).is_ok_and(|id| id.to_string() == spelling) {
                    spelling.to_owned()
                } else {
                    hex::encode(Sha256::digest(spelling))
                };
            let lock = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(lock_dir.join(lock_name))?;
            match lock.try_lock() {
                Ok(()) => {}
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(
                        io::Error::new(io::ErrorKind::WouldBlock, "session is in use").into(),
                    );
                }
                Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
            }
            let connection = connect(&db_path)?;
            connection.execute_batch(
                "CREATE TABLE IF NOT EXISTS messages (
                    sequence INTEGER PRIMARY KEY,
                    session_id TEXT NOT NULL,
                    payload TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS messages_by_session
                    ON messages(session_id, sequence);",
            )?;
            let exists: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE session_id = ?1)",
                [id.as_str()],
                |row| row.get(0),
            )?;
            if resume && !exists {
                return Err(
                    io::Error::new(io::ErrorKind::NotFound, "session was not found").into(),
                );
            }
            if !resume && exists {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "session ID already exists",
                )
                .into());
            }

            Ok(Self {
                id,
                db_path,
                lock: Arc::new(lock),
            })
        })
        .await?
    }
}

fn connect(path: &Path) -> Result<Connection, rusqlite::Error> {
    let connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    Ok(connection)
}

#[async_trait]
impl Session for SqliteSession {
    fn id(&self) -> &SessionId {
        &self.id
    }

    async fn load(&self) -> Result<Vec<Message>, AdapterError> {
        let path = self.db_path.clone();
        let id = self.id.to_string();
        tokio::task::spawn_blocking(move || {
            let connection = connect(&path)?;
            let mut statement = connection
                .prepare("SELECT payload FROM messages WHERE session_id = ?1 ORDER BY sequence")?;
            let rows = statement.query_map([id], |row| row.get::<_, String>(0))?;
            rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
        })
        .await?
    }

    async fn append(&mut self, messages: &[Message]) -> Result<(), AdapterError> {
        let payloads = messages
            .iter()
            .map(serde_json::to_string)
            .collect::<Result<Vec<_>, _>>()?;
        let path = self.db_path.clone();
        let id = self.id.to_string();
        // Keep a reference to the lease until this worker exits, even if its awaiter is dropped.
        let lock = Arc::clone(&self.lock);
        tokio::task::spawn_blocking(move || {
            let _lock = lock;
            let mut connection = connect(&path)?;
            let transaction = connection.transaction()?;
            {
                let mut insert = transaction
                    .prepare("INSERT INTO messages(session_id, payload) VALUES (?1, ?2)")?;
                for payload in payloads {
                    insert.execute(params![id, payload])?;
                }
            }
            transaction.commit()?;
            Ok(())
        })
        .await?
    }
}
