#![forbid(unsafe_code)]

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use hermes_contracts::{Message, SessionId};
use hermes_runtime::{AdapterError, Session};
use rusqlite::{Connection, OpenFlags, params};
use sha2::{Digest, Sha256};

pub struct SqliteSession {
    id: SessionId,
    db_path: PathBuf,
    lock: Arc<File>,
}

impl SqliteSession {
    pub async fn open(root: PathBuf, id: SessionId, resume: bool) -> Result<Self, AdapterError> {
        tokio::task::spawn_blocking(move || {
            fs::create_dir_all(&root)?;
            let root = root.canonicalize()?;
            let lock_dir = root.join("locks");
            match fs::create_dir(&lock_dir) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
            if lock_dir.canonicalize()? != lock_dir || !lock_dir.is_dir() {
                return Err(io::Error::other("invalid session lock directory").into());
            }
            let db_path = root.join("sessions.sqlite3");
            let spelling = id.as_str();
            // Keep existing UUID locks compatible with the original fixture build.
            let lock_name =
                if uuid::Uuid::parse_str(spelling).is_ok_and(|id| id.to_string() == spelling) {
                    spelling.to_owned()
                } else {
                    hex::encode(Sha256::digest(spelling))
                };
            let lock_path = lock_dir.join(lock_name);
            check_local_file(&lock_path)?;
            let lock = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(lock_path)?;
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

fn check_local_file(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.is_file() {
                return Err(io::Error::other(
                    "database and lock files must be local regular files",
                ));
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(io::Error::other(
                        "database and lock files cannot be reparse points",
                    ));
                }
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if metadata.nlink() != 1 {
                    return Err(io::Error::other(
                        "database and lock files cannot have hard links",
                    ));
                }
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn connect(path: &Path) -> Result<Connection, AdapterError> {
    for name in [
        "sessions.sqlite3",
        "sessions.sqlite3-journal",
        "sessions.sqlite3-wal",
        "sessions.sqlite3-shm",
    ] {
        check_local_file(&path.with_file_name(name))?;
    }
    let connection =
        Connection::open_with_flags(path, OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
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
