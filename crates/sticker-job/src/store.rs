use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use sticker_core::{ItemState, StickerId};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum JobError {
    #[error("job database operation failed")]
    Database(#[from] rusqlite::Error),
    #[error("migration item changed concurrently")]
    ConcurrentStateChange,
    #[error("migration item was not found")]
    NotFound,
    #[error("migration item data is invalid")]
    InvalidData,
    #[error("migration item transition is invalid")]
    InvalidTransition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredItem {
    pub id: StickerId,
    pub source_sha256: String,
    pub staged_path: String,
    pub state: ItemState,
    pub import_attempts: u32,
    pub before_snapshot_path: Option<String>,
    pub verify_outcome: Option<String>,
}

pub struct JobStore {
    connection: Connection,
}

impl JobStore {
    pub fn open(path: &Path) -> Result<Self, JobError> {
        let connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        let transaction = connection.unchecked_transaction()?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS migration_item (
               id TEXT PRIMARY KEY,
               source_sha256 TEXT NOT NULL,
               staged_path TEXT NOT NULL,
               state TEXT NOT NULL,
               import_attempts INTEGER NOT NULL DEFAULT 0,
               before_snapshot_path TEXT,
               verify_outcome TEXT,
               updated_at_unix_ms INTEGER NOT NULL
             );
             CREATE UNIQUE INDEX IF NOT EXISTS migration_item_idempotency
             ON migration_item(source_sha256, staged_path);",
        )?;
        transaction.commit()?;
        Ok(Self { connection })
    }

    pub fn open_existing(path: &Path) -> Result<Self, JobError> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_secs(5))?;
        validate_schema(&connection)?;
        Ok(Self { connection })
    }

    pub fn open_read_only(path: &Path) -> Result<Self, JobError> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        validate_schema(&connection)?;
        Ok(Self { connection })
    }

    pub fn create_item(
        &self,
        source_sha256: &str,
        staged_path: &str,
        state: ItemState,
    ) -> Result<StickerId, JobError> {
        if source_sha256.trim().is_empty() || staged_path.trim().is_empty() {
            return Err(JobError::InvalidData);
        }
        let transaction = self.connection.unchecked_transaction()?;
        let candidate = StickerId::new();
        transaction.execute(
            "INSERT INTO migration_item
             (id, source_sha256, staged_path, state, updated_at_unix_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(source_sha256, staged_path) DO NOTHING",
            params![
                candidate.to_string(),
                source_sha256,
                staged_path,
                state.as_str(),
                now_ms()?
            ],
        )?;
        let id = transaction.query_row(
            "SELECT id FROM migration_item WHERE source_sha256 = ?1 AND staged_path = ?2",
            params![source_sha256, staged_path],
            |row| row.get::<_, String>(0),
        )?;
        transaction.commit()?;
        StickerId::parse(&id).map_err(|_| JobError::InvalidData)
    }

    pub fn transition(
        &self,
        id: StickerId,
        expected: ItemState,
        target: ItemState,
    ) -> Result<(), JobError> {
        expected
            .next(target)
            .map_err(|_| JobError::InvalidTransition)?;
        let transaction = self.connection.unchecked_transaction()?;
        let changed = transaction.execute(
            "UPDATE migration_item SET state = ?1, updated_at_unix_ms = ?2
             WHERE id = ?3 AND state = ?4",
            params![
                target.as_str(),
                now_ms()?,
                id.to_string(),
                expected.as_str()
            ],
        )?;
        require_one(changed)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn mark_import_started(
        &self,
        id: StickerId,
        before_snapshot_path: &str,
    ) -> Result<(), JobError> {
        if before_snapshot_path.trim().is_empty() {
            return Err(JobError::InvalidData);
        }
        let transaction = self.connection.unchecked_transaction()?;
        let changed = transaction.execute(
            "UPDATE migration_item
             SET state = ?1, before_snapshot_path = ?2,
                 import_attempts = import_attempts + 1, updated_at_unix_ms = ?3
             WHERE id = ?4 AND state = ?5",
            params![
                ItemState::Importing.as_str(),
                before_snapshot_path,
                now_ms()?,
                id.to_string(),
                ItemState::Queued.as_str()
            ],
        )?;
        require_one(changed)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn recover_item(&self, id: StickerId) -> Result<StoredItem, JobError> {
        let transaction = self.connection.unchecked_transaction()?;
        let changed = transaction.execute(
            "UPDATE migration_item SET state = ?1, updated_at_unix_ms = ?2
             WHERE id = ?3 AND state = ?4 AND before_snapshot_path IS NOT NULL",
            params![
                ItemState::Verifying.as_str(),
                now_ms()?,
                id.to_string(),
                ItemState::Importing.as_str()
            ],
        )?;
        require_one(changed)?;
        let item = query_item(&transaction, id)?;
        transaction.commit()?;
        Ok(item)
    }

    pub fn get_item(&self, id: StickerId) -> Result<StoredItem, JobError> {
        query_item(&self.connection, id)
    }

    pub fn pending_items(&self) -> Result<Vec<StoredItem>, JobError> {
        let mut statement = self.connection.prepare(
            "SELECT id, source_sha256, staged_path, state, import_attempts,
                    before_snapshot_path, verify_outcome
             FROM migration_item
             WHERE state IN (?1, ?2, ?3)
             ORDER BY rowid",
        )?;
        let rows = statement.query_map(
            params![
                ItemState::Queued.as_str(),
                ItemState::Importing.as_str(),
                ItemState::Verifying.as_str()
            ],
            row_to_item,
        )?;
        rows.map(|row| row?.try_into()).collect()
    }

    pub fn all_items(&self) -> Result<Vec<StoredItem>, JobError> {
        let mut statement = self.connection.prepare(
            "SELECT id, source_sha256, staged_path, state, import_attempts,
                    before_snapshot_path, verify_outcome
             FROM migration_item ORDER BY rowid",
        )?;
        let rows = statement.query_map([], row_to_item)?;
        rows.map(|row| row?.try_into()).collect()
    }

    pub(crate) fn finish_verification(
        &self,
        id: StickerId,
        target: ItemState,
        outcome: &str,
    ) -> Result<(), JobError> {
        ItemState::Verifying
            .next(target)
            .map_err(|_| JobError::InvalidTransition)?;
        let transaction = self.connection.unchecked_transaction()?;
        let changed = transaction.execute(
            "UPDATE migration_item SET state = ?1, verify_outcome = ?2,
             updated_at_unix_ms = ?3 WHERE id = ?4 AND state = ?5",
            params![
                target.as_str(),
                outcome,
                now_ms()?,
                id.to_string(),
                ItemState::Verifying.as_str()
            ],
        )?;
        require_one(changed)?;
        transaction.commit()?;
        Ok(())
    }
}

fn validate_schema(connection: &Connection) -> Result<(), JobError> {
    let count: i64 = connection.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'migration_item'",
        [],
        |row| row.get(0),
    )?;
    if count == 1 {
        Ok(())
    } else {
        Err(JobError::InvalidData)
    }
}

fn require_one(changed: usize) -> Result<(), JobError> {
    if changed == 1 {
        Ok(())
    } else {
        Err(JobError::ConcurrentStateChange)
    }
}

fn now_ms() -> Result<i64, JobError> {
    let value = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| JobError::InvalidData)?
        .as_millis();
    i64::try_from(value).map_err(|_| JobError::InvalidData)
}

type RawItem = (
    String,
    String,
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
);

fn row_to_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawItem> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
    ))
}

impl TryFrom<RawItem> for StoredItem {
    type Error = JobError;
    fn try_from(raw: RawItem) -> Result<Self, Self::Error> {
        Ok(Self {
            id: StickerId::parse(&raw.0).map_err(|_| JobError::InvalidData)?,
            source_sha256: raw.1,
            staged_path: raw.2,
            state: ItemState::parse(&raw.3).map_err(|_| JobError::InvalidData)?,
            import_attempts: u32::try_from(raw.4).map_err(|_| JobError::InvalidData)?,
            before_snapshot_path: raw.5,
            verify_outcome: raw.6,
        })
    }
}

fn query_item(connection: &Connection, id: StickerId) -> Result<StoredItem, JobError> {
    let raw = connection
        .query_row(
            "SELECT id, source_sha256, staged_path, state, import_attempts,
                    before_snapshot_path, verify_outcome FROM migration_item WHERE id = ?1",
            [id.to_string()],
            row_to_item,
        )
        .optional()?
        .ok_or(JobError::NotFound)?;
    raw.try_into()
}
